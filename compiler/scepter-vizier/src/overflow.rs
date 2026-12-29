//! `--release --overflow-checks`: whole numbers that do not fit are E0503, and loops still run with vectors.
//!
//! A check behind every `+` is a way out of the loop, and with one of those no compiler makes vectors. So innermost loops get a fast copy
//! (or, if `loops.rs` has made one already, that is used) in which nothing is checked at once:
//!
//! - Numbers that only depend on the loop variable (`i * n + k`) are looked at **once, before the loop**: if the first and the last one
//!   fit, all of them do.
//! - Everything else leaves a mark when it **may** have gone wrong (`Inst::Suspect`), one `or` for each lane of a vector. For a sum, the
//!   size of the numbers that are added is collected instead, and `start + count * size` has to fit.
//! - The loop runs in pieces. After each one the marks are looked at. If there is one, the variables get the values back that they had
//!   before the piece, and the exact copy of the loop goes on from there, with a check behind every operation. It finds the place, or it
//!   finds that all is well: a mark is only a suspicion.
//!
//! In a loop that writes into a list, each piece runs twice: first without writing, to collect the marks, then with it. Otherwise numbers
//! that are wrong could be left in the list.

use std::collections::{HashMap, HashSet};

use scepter_ir::validate::{def, successors, term_uses, uses};
use scepter_ir::{Block, BlockId, Builtin, Const, FastLoop, Func, Inst, Ix, Local, LocalId};
use scepter_ir::{Program, Suspicion, Term};
use scepter_sema::{Prim, Type};
use scepter_syntax::ast::{BinOp, UnOp};

use crate::loops::{Loop, innermost, redirect};

/// The iterations of one piece. Large enough that looking at the marks costs nothing.
const PIECE: i64 = 1 << 16;
/// If the piece runs twice, its data should still be in the cache the second time.
const PIECE_TWICE: i64 = 1 << 11;

const I64: Type = Type::Prim(Prim::I64);
const BOOL: Type = Type::Prim(Prim::Bool);

pub fn fast_checks(program: &mut Program) {
    for f in &mut program.funcs {
        for header in 0..f.blocks.len() as BlockId {
            // The exact copy of a loop that has a fast one stays as it is.
            if exact_of(f).values().any(|(_, exact)| *exact == header) {
                continue;
            }
            if let Some(l) = counted(f, header) {
                rewrite(f, l);
            }
        }
    }
}

/// For the header of every fast loop: the block with its guard, and the header of the exact loop.
fn exact_of(f: &Func) -> HashMap<BlockId, (BlockId, BlockId)> {
    let mut out = HashMap::new();
    for (b, block) in f.blocks.iter().enumerate() {
        if let (
            Some(Inst::LoopGuard { .. }),
            Term::Branch {
                then_block,
                else_block,
                ..
            },
        ) = (block.insts.last(), &block.term)
            && f.fast_loops.iter().any(|l| l.blocks[0] == *then_block)
        {
            out.insert(*then_block, (b as BlockId, *else_block));
        }
    }
    out
}

/// An innermost loop that counts up by one.
struct Counted {
    header: BlockId,
    /// Without the header.
    blocks: Vec<BlockId>,
    body: BlockId,
    exit: BlockId,
    cur: LocalId,
    stop: LocalId,
    one: LocalId,
    go: LocalId,
}

fn is_one(f: &Func, x: LocalId) -> bool {
    let mut defs = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| def(i) == Some(x))
        .peekable();
    let one = Const::Int(1);
    defs.peek().is_some() && defs.all(|i| matches!(i, Inst::Const { value, .. } if *value == one))
}

fn counted(f: &Func, header: BlockId) -> Option<Counted> {
    let h = &f.blocks[header as usize];
    let Term::Branch {
        cond,
        then_block: body,
        else_block: exit,
    } = h.term
    else {
        return None;
    };
    let [test] = &h.insts[..] else { return None };
    let (go, cur, stop) = match test {
        Inst::RangeContinues { dst, cur, stop, .. } => (*dst, *cur, *stop),
        // `for x in xs`
        Inst::Binary {
            dst,
            op: BinOp::Lt,
            lhs,
            rhs,
            ..
        } => (*dst, *lhs, *rhs),
        _ => return None,
    };
    if go != cond || *f.ty(cur) != I64 {
        return None;
    }
    let blocks = innermost(f, header, body)?;
    if blocks.contains(&exit) {
        return None;
    }
    let insts = || blocks.iter().flat_map(|b| &f.blocks[*b as usize].insts);
    let mut steps = insts().filter(|i| def(i) == Some(cur));
    let one = match (steps.next(), steps.next()) {
        (
            Some(
                Inst::RangeAdvance { step: one, .. }
                | Inst::Binary {
                    op: BinOp::Add,
                    rhs: one,
                    ..
                },
            ),
            None,
        ) if is_one(f, *one) => *one,
        _ => return None,
    };
    // `cur = cur + 1`, and not `cur = x + 1`
    let own = insts().all(|i| def(i) != Some(cur) || uses(i).contains(&cur));
    if !own || insts().any(|i| [Some(stop), Some(one)].contains(&def(i))) {
        return None;
    }
    // The only way out is the header.
    let leaves = |b: &BlockId| {
        let next = successors(&f.blocks[*b as usize].term);
        next.is_empty() || next.iter().any(|s| *s != header && !blocks.contains(s))
    };
    if blocks.iter().any(leaves) {
        return None;
    }
    Some(Counted {
        header,
        blocks,
        body,
        exit,
        cur,
        stop,
        one,
        go,
    })
}

type Place = (BlockId, usize);

#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// It has been looked at before the loop.
    Proven,
    Marked,
    /// A sum: the other number of the addition.
    Sum(LocalId),
}

struct Sum {
    var: LocalId,
    down: bool,
}

/// Can this instruction only go wrong by overflow, and does it change nothing but locals and numbered buffers?
fn quiet(f: &Func, i: &Inst) -> bool {
    let prim = |x: &LocalId| f.ty(*x).prim().filter(|p| *p != Prim::Str);
    let int = |x: &LocalId| prim(x).is_some_and(Prim::is_int);
    match i {
        Inst::Const { dst, .. } | Inst::LoadGlobal { dst, .. } | Inst::GetField { dst, .. } => {
            prim(dst).is_some()
        }
        Inst::Copy { .. }
        | Inst::ListGetUnchecked { .. }
        | Inst::ListSetUnchecked { .. }
        | Inst::RangeContinues { .. }
        | Inst::RangeAdvance { .. }
        | Inst::Forget { .. } => true,
        Inst::Binary { op, lhs, rhs, .. } => match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => prim(lhs).is_some(),
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => prim(lhs).is_some(),
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                prim(lhs).is_some()
            }
            // By a number that is known, and neither 0 nor -1
            BinOp::FloorDiv | BinOp::Mod => {
                let mut defs = f
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter(|i| def(i) == Some(*rhs))
                    .peekable();
                int(lhs)
                    && defs.peek().is_some()
                    && defs.all(|i| {
                        matches!(i, Inst::Const { value: Const::Int(v), .. } if *v != 0 && *v != -1)
                    })
            }
            _ => false,
        },
        Inst::Unary { op, src, .. } => *op != UnOp::Neg || !int(src),
        Inst::Convert { dst, src, .. } => match (prim(dst), prim(src)) {
            (Some(to), Some(from)) if from.is_int() => match (to.int_range(), from.int_range()) {
                (Some(t), Some(s)) => t.0 <= s.0 && s.1 <= t.1,
                _ => to.is_float(),
            },
            (Some(to), Some(from)) => from == to || (from, to) == (Prim::F32, Prim::F64),
            _ => false,
        },
        Inst::Builtin {
            dst: Some(dst),
            which: Builtin::Min | Builtin::Max,
            ..
        } => prim(dst).is_some(),
        _ => false,
    }
}

fn arithmetic(f: &Func, i: &Inst) -> bool {
    matches!(i, Inst::Binary { op: BinOp::Add | BinOp::Sub | BinOp::Mul, lhs, .. } if f.ty(*lhs).is_int())
}

struct Plan {
    ways: HashMap<Place, Way>,
    fits: Vec<Ix>,
    sums: Vec<Sum>,
    /// The variables that have to get their old values back.
    kept: Vec<LocalId>,
    /// It writes: each piece runs twice.
    twice: bool,
}

/// What to do with each operation. None: the loop keeps its checks.
fn plan(f: &Func, l: &Counted, exact: Option<&Counted>) -> Option<Plan> {
    let places = || {
        l.blocks.iter().flat_map(|b| {
            let insts = f.blocks[*b as usize].insts.iter().enumerate();
            insts.map(move |(i, inst)| ((*b, i), inst))
        })
    };
    let mut defs: HashMap<LocalId, Vec<Place>> = HashMap::new();
    let mut reads: HashMap<LocalId, Vec<Place>> = HashMap::new();
    for (at, inst) in places() {
        if let Some(d) = def(inst) {
            defs.entry(d).or_default().push(at);
        }
        for u in uses(inst) {
            reads.entry(u).or_default().push(at);
        }
    }
    for b in &l.blocks {
        for u in term_uses(&f.blocks[*b as usize].term) {
            reads.entry(u).or_default().push((*b, usize::MAX));
        }
    }
    let inst = |at: Place| &f.blocks[at.0 as usize].insts[at.1];

    // Numbers that follow from the loop variable
    let var = f.blocks[l.body as usize]
        .insts
        .iter()
        .find_map(|i| match i {
            Inst::Copy { dst, src } if *src == l.cur && defs[dst].len() == 1 => Some(*dst),
            _ => None,
        });
    let mut ways: HashMap<Place, Way> = HashMap::new();
    let mut fits = Vec::new();
    if let Some(var) = var {
        let look = Loop {
            f,
            defs: &defs,
            var,
            body: l.body,
        };
        for (at, i) in places() {
            if arithmetic(f, i)
                && let Some(d) = def(i)
                && defs[&d].len() == 1
                && let Some(ix) = look.affine(d, (at.0, at.1 + 1))
            {
                ways.insert(at, Way::Proven);
                if !fits.contains(&ix) {
                    fits.push(ix);
                }
            }
        }
    }
    // The step of `for x in xs`
    for at in &defs[&l.cur] {
        if arithmetic(f, inst(*at)) {
            ways.insert(*at, Way::Proven);
        }
    }
    let open: Vec<Place> = places()
        .filter(|(at, i)| arithmetic(f, i) && !ways.contains_key(at))
        .map(|p| p.0)
        .collect();
    let proven = Plan {
        ways: ways.clone(),
        fits: fits.clone(),
        sums: vec![],
        kept: vec![],
        twice: false,
    };
    // Without a fast copy there is nothing to win from the loop variable alone.
    let only_proven = (exact.is_some() && !fits.is_empty()).then_some(proven);
    if open.is_empty() || !places().all(|(_, i)| quiet(f, i)) {
        return only_proven;
    }

    // Variables that keep something from one iteration to the next: only sums, `min`, `max` and the like are possible with vectors.
    let mine = |b: BlockId| {
        let within = |l: &Counted| l.header == b || l.blocks.contains(&b);
        within(l) || exact.is_some_and(within)
    };
    let mut before: HashSet<LocalId> = f.params.iter().copied().collect();
    for (b, block) in f.blocks.iter().enumerate() {
        if !mine(b as BlockId) {
            before.extend(block.insts.iter().filter_map(def));
        }
    }
    let mut kept: Vec<LocalId> = defs
        .keys()
        .filter(|d| before.contains(d) && **d != l.cur)
        .copied()
        .collect();
    kept.sort_unstable();
    let mut sums = Vec::new();
    for s in &kept {
        let [at] = defs[s][..] else {
            return only_proven;
        };
        let used = reads.get(s).cloned().unwrap_or_default();
        if used.iter().all(|u| u.0 == at.0 && u.1 > at.1) {
            continue; // each iteration gives it a new value first
        }
        // `s = s + x`, or `t = s + x` and `s = t`
        let from = match inst(at) {
            Inst::Copy { src, .. } => match defs.get(src).map(Vec::as_slice) {
                Some([d]) if reads[src] == [at] && d.0 == at.0 && d.1 < at.1 => *d,
                _ => return only_proven,
            },
            _ => at,
        };
        if used != [from] {
            return only_proven;
        }
        match inst(from) {
            i @ Inst::Binary { op, lhs, rhs, .. } if arithmetic(f, i) && *op != BinOp::Mul => {
                let x = match (lhs == s, rhs == s) {
                    (true, false) => *rhs,
                    (false, true) if *op == BinOp::Add => *lhs,
                    _ => return only_proven,
                };
                ways.insert(from, Way::Sum(x));
                sums.push(Sum {
                    var: *s,
                    down: *op == BinOp::Sub,
                });
            }
            Inst::Binary {
                op: BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor,
                lhs,
                rhs,
                ..
            } if lhs != rhs => {}
            Inst::Builtin { args, .. } if args.iter().filter(|a| *a == s).count() == 1 => {}
            _ => return only_proven,
        }
    }
    for at in open {
        ways.entry(at).or_insert(Way::Marked);
    }

    // A loop that writes runs twice: what the first look calculates may be wrong, and nobody may see it, neither in a list (also
    // because of an `if` that went the wrong way) nor behind the place of an error.
    let twice = places().any(|(_, i)| matches!(i, Inst::ListSetUnchecked { .. }));
    // Buffers that are read and written: always the same item, and first read, then written.
    for (put, i) in places() {
        let Inst::ListSetUnchecked { index, buffer, .. } = i else {
            continue;
        };
        for (get, j) in places() {
            let Inst::ListGetUnchecked {
                index: other,
                buffer: Some(b),
                ..
            } = j
            else {
                continue;
            };
            if b != buffer {
                continue;
            }
            let look = var.map(|var| Loop {
                f,
                defs: &defs,
                var,
                body: l.body,
            });
            let same = look.is_some_and(|k| {
                let (a, b) = (k.affine(*index, put), k.affine(*other, get));
                a.is_some() && a == b
            });
            let first = get.0 == put.0 && get.1 < put.1 || get.0 == l.body && put.0 != l.body;
            if !same || !first {
                return only_proven;
            }
        }
    }
    Some(Plan {
        ways,
        fits,
        sums,
        kept,
        twice,
    })
}

struct Maker<'a> {
    f: &'a mut Func,
}

impl Maker<'_> {
    fn local(&mut self, ty: Type) -> LocalId {
        self.f.locals.push(Local {
            name: String::new(),
            ty,
            is_temp: true,
        });
        (self.f.locals.len() - 1) as LocalId
    }

    fn block(&mut self, insts: Vec<Inst>, term: Term) -> BlockId {
        self.f.blocks.push(Block {
            insts,
            term,
            origin: None,
        });
        (self.f.blocks.len() - 1) as BlockId
    }
}

fn copies(pairs: &[(LocalId, LocalId)]) -> Vec<Inst> {
    let copy = |(dst, src): &(LocalId, LocalId)| Inst::Copy {
        dst: *dst,
        src: *src,
    };
    pairs.iter().map(copy).collect()
}

/// The signed type with as many bits: the marks of an operation have the width of its numbers.
fn marks_of(ty: &Type) -> Type {
    Type::Prim(match ty.prim().map_or(64, Prim::bits) {
        8 => Prim::I8,
        16 => Prim::I16,
        32 => Prim::I32,
        _ => Prim::I64,
    })
}

fn rewrite(f: &mut Func, l: Counted) {
    let known = exact_of(f).get(&l.header).copied();
    let exact = known.and_then(|(_, x)| counted(f, x));
    if known.is_some() && exact.is_none() {
        return;
    }
    let Some(plan) = plan(f, &l, exact.as_ref()) else {
        return;
    };
    let mut m = Maker { f };

    // The loop that is changed: the fast copy if there is one, otherwise a new copy.
    let fast = match known {
        Some(_) => Copied::same(&l),
        None => Copied::of(&mut m, &l),
    };
    let exact = known.map_or(l.header, |(_, x)| x);
    let start = if plan.sums.is_empty() && !plan.ways.values().any(|w| *w == Way::Marked) {
        without_checks(m.f, &fast, &plan);
        fast.header
    } else {
        in_pieces(&mut m, &l, &fast, &plan, exact)
    };
    // In front of it: do the numbers that follow from the loop variable fit?
    let start = if plan.fits.is_empty() {
        start
    } else {
        let ok = m.local(BOOL);
        m.block(
            vec![Inst::IndexFits {
                dst: ok,
                cur: l.cur,
                stop: l.stop,
                all: plan.fits.clone(),
            }],
            Term::Branch {
                cond: ok,
                then_block: start,
                else_block: exact,
            },
        )
    };
    match known {
        Some((guard, _)) => {
            if let Term::Branch { then_block, .. } = &mut m.f.blocks[guard as usize].term {
                *then_block = start;
            }
        }
        None => {
            // Every way into the loop goes to the new copy; only this pass itself leads to the old one.
            let into = HashMap::from([(l.header, start)]);
            let old = m.f.blocks.len() as BlockId;
            for b in 0..old {
                let own = b == l.header || l.blocks.contains(&b);
                if !own && !fast.made_here(b) {
                    redirect(&mut m.f.blocks[b as usize].term, &into);
                }
            }
        }
    }
}

/// Where the blocks of the loop are in the copy that is changed.
struct Copied {
    header: BlockId,
    map: HashMap<BlockId, BlockId>,
    /// The first block that this pass has made for the loop.
    first_new: BlockId,
}

impl Copied {
    fn same(l: &Counted) -> Copied {
        let all = l.blocks.iter().chain([&l.header]);
        Copied {
            header: l.header,
            map: all.map(|b| (*b, *b)).collect(),
            first_new: BlockId::MAX,
        }
    }

    fn of(m: &mut Maker, l: &Counted) -> Copied {
        let first = m.f.blocks.len() as BlockId;
        let order: Vec<BlockId> = [l.header].into_iter().chain(l.blocks.clone()).collect();
        let map: HashMap<BlockId, BlockId> = order
            .iter()
            .enumerate()
            .map(|(i, b)| (*b, first + i as BlockId))
            .collect();
        for b in &order {
            let mut copy = m.f.blocks[*b as usize].clone();
            redirect(&mut copy.term, &map);
            if *b == l.header {
                copy.insts = vec![Inst::RangeContinues {
                    dst: l.go,
                    cur: l.cur,
                    stop: l.stop,
                    step: l.one,
                }];
            }
            m.f.blocks.push(copy);
        }
        Copied {
            header: map[&l.header],
            map,
            first_new: first,
        }
    }

    fn made_here(&self, b: BlockId) -> bool {
        b >= self.first_new
    }
}

/// The arithmetic of the loop without checks, where the plan says so.
fn without_checks(f: &mut Func, at: &Copied, plan: &Plan) {
    for ((b, i), way) in &plan.ways {
        let inst = &mut f.blocks[at.map[b] as usize].insts[*i];
        if let Inst::Binary {
            dst, op, lhs, rhs, ..
        } = inst
        {
            *inst = Inst::Wrapping {
                dst: *dst,
                op: *op,
                lhs: *lhs,
                rhs: *rhs,
                small: *way == Way::Marked,
            };
        }
    }
}

/// The loop in pieces, with marks. Gives the block where it starts.
fn in_pieces(m: &mut Maker, l: &Counted, fast: &Copied, plan: &Plan, exact: BlockId) -> BlockId {
    let (go, end) = (m.local(BOOL), m.local(I64));
    // The values before the piece
    let kept: Vec<(LocalId, LocalId)> = [l.cur]
        .into_iter()
        .chain(plan.kept.clone())
        .map(|v| {
            let ty = m.f.ty(v).clone();
            (v, m.local(ty))
        })
        .collect();
    let back: Vec<(LocalId, LocalId)> = kept.clone();
    let mut init: Vec<Inst> = copies(&kept.iter().map(|(v, k)| (*k, *v)).collect::<Vec<_>>());
    init.push(Inst::PieceEnd {
        dst: end,
        cur: l.cur,
        stop: l.stop,
        most: if plan.twice { PIECE_TWICE } else { PIECE },
    });

    // The marks: for each width one for signs and one for anything that is not 0, and one for each sum.
    let mut marks: Vec<(Type, bool, LocalId)> = Vec::new();
    let mut sizes: HashMap<LocalId, LocalId> = HashMap::new();
    for s in &plan.sums {
        let ty = m.f.ty(s.var).clone();
        sizes.insert(s.var, m.local(ty));
    }

    // Before anything is changed: a copy of the loop that writes nothing, if it has to run twice.
    let marked = if plan.twice {
        first_look(m, l, fast)
    } else {
        Copied::again(fast)
    };
    let mut order: Vec<(BlockId, usize)> = plan.ways.keys().copied().collect();
    order.sort_unstable_by(|a, b| b.cmp(a)); // from the end, so that the places stay right
    for (b, i) in order {
        let way = plan.ways[&(b, i)];
        let block = marked.map[&b] as usize;
        let i = marked.moved(b, i);
        let Inst::Binary {
            dst, op, lhs, rhs, ..
        } = m.f.blocks[block].insts[i].clone()
        else {
            continue;
        };
        let mut new = Vec::new();
        match way {
            Way::Proven => {}
            Way::Sum(x) => {
                // The variable of the sum: `dst`, or what `dst` is copied to.
                let var = plan
                    .sums
                    .iter()
                    .map(|s| s.var)
                    .find(|v| *v == lhs || *v == rhs)
                    .unwrap_or(dst);
                new.push(Inst::Suspect {
                    marks: sizes[&var],
                    how: Suspicion::Size,
                    lhs: x,
                    rhs: x,
                });
            }
            Way::Marked => {
                let ty = marks_of(m.f.ty(lhs));
                let how = match op {
                    BinOp::Add => Suspicion::Add,
                    BinOp::Sub => Suspicion::Sub,
                    _ => Suspicion::Mul,
                };
                let sign = how != Suspicion::Mul;
                let found = marks.iter().find(|k| k.0 == ty && k.1 == sign).map(|k| k.2);
                let mark = found.unwrap_or_else(|| {
                    let x = m.local(ty.clone());
                    marks.push((ty, sign, x));
                    x
                });
                new.push(Inst::Suspect {
                    marks: mark,
                    how,
                    lhs,
                    rhs,
                });
            }
        }
        new.push(Inst::Wrapping {
            dst,
            op,
            lhs,
            rhs,
            small: way == Way::Marked,
        });
        m.f.blocks[block].insts.splice(i..=i, new);
    }
    // The header of the loop with marks ends at the end of the piece.
    for i in &mut m.f.blocks[marked.header as usize].insts {
        if let Inst::RangeContinues { stop, .. } = i {
            *stop = end;
        }
    }

    // The checks behind a piece, from the last to the first
    let again = m.block(copies(&back), Term::Jump(exact));
    let head = m.block(
        vec![Inst::RangeContinues {
            dst: go,
            cur: l.cur,
            stop: l.stop,
            step: l.one,
        }],
        Term::Unreachable, // below
    );
    let mut next = head;
    if plan.twice {
        // All is well: once more from the start of the piece, and this time it writes.
        without_checks(m.f, fast, plan);
        for i in &mut m.f.blocks[fast.header as usize].insts {
            if let Inst::RangeContinues { stop, .. } = i {
                *stop = end;
            }
        }
        if let Term::Branch { else_block, .. } = &mut m.f.blocks[fast.header as usize].term {
            *else_block = head;
        }
        next = m.block(copies(&back), Term::Jump(fast.header));
    }
    for s in &plan.sums {
        let ok = m.local(BOOL);
        let old = |v: LocalId| kept.iter().find(|k| k.0 == v).map_or(v, |k| k.1);
        next = m.block(
            vec![Inst::SumFits {
                dst: ok,
                start: old(s.var),
                sizes: sizes[&s.var],
                from: old(l.cur),
                to: l.cur,
                down: s.down,
            }],
            Term::Branch {
                cond: ok,
                then_block: next,
                else_block: again,
            },
        );
    }
    for (ty, sign, mark) in &marks {
        let (zero, bad) = (m.local(ty.clone()), m.local(BOOL));
        next = m.block(
            vec![
                Inst::Const {
                    dst: zero,
                    value: Const::Int(0),
                },
                Inst::Binary {
                    dst: bad,
                    op: if *sign { BinOp::Lt } else { BinOp::Ne },
                    lhs: *mark,
                    rhs: zero,
                    loc: scepter_syntax::source::Span::default(),
                },
            ],
            Term::Branch {
                cond: bad,
                then_block: again,
                else_block: next,
            },
        );
    }
    if let Term::Branch { else_block, .. } = &mut m.f.blocks[marked.header as usize].term {
        *else_block = next;
    }
    let all_marks = marks.iter().map(|k| k.2).chain(sizes.values().copied());
    let mut all_marks: Vec<LocalId> = all_marks.collect();
    all_marks.sort_unstable();
    init.extend(all_marks.into_iter().map(|dst| Inst::Const {
        dst,
        value: Const::Int(0),
    }));
    let init = m.block(init, Term::Jump(marked.header));
    m.f.blocks[head as usize].term = Term::Branch {
        cond: go,
        then_block: init,
        else_block: l.exit,
    };
    head
}

/// The copy that collects the marks.
struct Marked {
    header: BlockId,
    map: HashMap<BlockId, BlockId>,
    /// For each old block: the instructions that are left out in the copy.
    left_out: HashMap<BlockId, Vec<usize>>,
}

impl Marked {
    /// Where instruction `i` of the old block is in the copy.
    fn moved(&self, b: BlockId, i: usize) -> usize {
        let gone = self.left_out.get(&b);
        i - gone.map_or(0, |g| g.iter().filter(|k| **k < i).count())
    }
}

impl Copied {
    /// The same blocks: nothing has to run twice.
    fn again(c: &Copied) -> Marked {
        Marked {
            header: c.header,
            map: c.map.clone(),
            left_out: HashMap::new(),
        }
    }
}

/// A copy of the fast loop that writes into no list. Its buffers get numbers of their own.
fn first_look(m: &mut Maker, l: &Counted, fast: &Copied) -> Marked {
    let first = m.f.blocks.len() as BlockId;
    let order: Vec<BlockId> = [l.header].into_iter().chain(l.blocks.clone()).collect();
    let map: HashMap<BlockId, BlockId> = order
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, first + i as BlockId))
        .collect();
    let inside: HashMap<BlockId, BlockId> = map.iter().map(|(b, n)| (fast.map[b], *n)).collect();
    let next_buffer =
        m.f.fast_loops
            .iter()
            .map(|l| l.buffers.len())
            .sum::<usize>() as u32;
    let old =
        m.f.fast_loops
            .iter()
            .position(|k| k.blocks[0] == fast.header);
    // Only the buffers that are read are needed.
    let base = old.map_or(0, |k| m.f.fast_loops[k].first_buffer);
    let mut read: Vec<u32> = order
        .iter()
        .flat_map(|b| &m.f.blocks[fast.map[b] as usize].insts)
        .filter_map(|i| match i {
            Inst::ListGetUnchecked { buffer, .. } => *buffer,
            _ => None,
        })
        .collect();
    read.sort_unstable();
    read.dedup();
    let mut left_out = HashMap::new();
    for b in &order {
        let mut copy = m.f.blocks[fast.map[b] as usize].clone();
        redirect(&mut copy.term, &inside);
        let mut gone = Vec::new();
        let mut insts = Vec::new();
        for (i, mut inst) in copy.insts.into_iter().enumerate() {
            match &mut inst {
                Inst::ListSetUnchecked { .. } => {
                    gone.push(i);
                    continue;
                }
                Inst::ListGetUnchecked {
                    buffer: Some(k), ..
                } => {
                    if let Some(at) = read.iter().position(|r| r == k) {
                        *k = next_buffer + at as u32;
                    }
                }
                _ => {}
            }
            insts.push(inst);
        }
        copy.insts = insts;
        copy.origin = None; // the profile counts an iteration once
        left_out.insert(*b, gone);
        m.f.blocks.push(copy);
    }
    if let Some(k) = old {
        let all = &m.f.fast_loops[k].buffers;
        let mut buffers: Vec<_> = read
            .iter()
            .map(|r| all[(r - base) as usize].clone())
            .collect();
        buffers.iter_mut().for_each(|b| b.written = false);
        m.f.fast_loops.push(FastLoop {
            blocks: order.iter().map(|b| map[b]).collect(),
            first_buffer: next_buffer,
            buffers,
        });
    }
    Marked {
        header: map[&l.header],
        map,
        left_out,
    }
}
