//! Bounds-check hoisting and aliasing proofs for innermost `range` loops (DQ-33, DQ-40).
//!
//! A loop such as
//!
//! ```text
//! for i in range(n):
//!     y[i] = y[i] + k * x[i]
//! ```
//!
//! checks `i` against `len(x)` and `len(y)` in every iteration, and the C compiler or LLVM must
//! assume that a store into `y` may change `x`. This pass makes a second copy of the loop without
//! those checks, and a guard in front that chooses:
//!
//! - every index is affine in the loop variable (`a*i + b` with `a`, `b` constant in the loop), so it
//!   is in range for the whole loop exactly when it is in range in the first and the last iteration;
//! - two different list objects never share a buffer, so comparing the list pointers once **proves**
//!   that the buffers do not overlap. Inside the fast loop each buffer has a number, and the back
//!   ends may say `restrict` (C) or `noalias` (LLVM) for them. This is the only place they do.
//!
//! When the guard fails, the original loop runs with all its checks, so errors (code, position, and
//! everything printed or stored before them) are unchanged.

use std::collections::{HashMap, HashSet};

use scepter_sema::{Prim, Type};
use scepter_syntax::ast::BinOp;

use scepter_ir::needs_rc;
use scepter_ir::validate::{def, successors};
use scepter_ir::{Access, Block, BlockId, Buffer, Const, FastLoop, Func, Inst, Ix, Local, LocalId};
use scepter_ir::{Program, Term};

use crate::python::Calls;

pub fn hoist_checks(program: &mut Program, python: &Calls) {
    let heap: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| f.locals.iter().map(|l| needs_rc(&l.ty, program)).collect())
        .collect();
    // Functions that change no list and no reference count: calls to them may stay in the loop.
    let mut plain: Vec<bool> = program.funcs.iter().map(|f| !f.par_body).collect();
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let ok = f.blocks.iter().flat_map(|b| &b.insts).all(|i| match i {
                Inst::Call { func, .. } => plain[*func as usize],
                _ => harmless(i, &heap[fi]) && !python.by(i, f),
            });
            if plain[fi] && !ok {
                plain[fi] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (fi, f) in program.funcs.iter_mut().enumerate() {
        for header in 0..f.blocks.len() as BlockId {
            if let Some(plan) = plan(f, header, &heap[fi], &plain, python) {
                apply(f, header, plan);
            }
        }
    }
}

/// Instructions that cannot change the length or the identity of a list, free an object or allocate.
fn harmless(inst: &Inst, heap: &[bool]) -> bool {
    match inst {
        Inst::Const { .. }
        | Inst::Copy { .. }
        | Inst::Unary { .. }
        | Inst::Binary { .. }
        | Inst::Convert { .. }
        | Inst::GetField { .. }
        | Inst::ListGet { .. }
        | Inst::ListGetUnchecked { .. }
        | Inst::EnumTag { .. }
        | Inst::EnumPayload { .. }
        | Inst::LoadGlobal { .. }
        | Inst::Vec { .. }
        | Inst::RangeContinues { .. }
        | Inst::RangeAdvance { .. }
        | Inst::Forget { .. } => match def(inst) {
            // `a + b` on strings allocates.
            Some(d) => !(heap[d as usize] && matches!(inst, Inst::Binary { .. })),
            None => true,
        },
        Inst::Builtin { dst, args, .. } => {
            dst.is_some_and(|d| !heap[d as usize]) && !args.is_empty()
        }
        Inst::Intrinsic { dst, .. } => !heap[*dst as usize],
        Inst::SetField { value, .. } | Inst::ListSet { value, .. } => !heap[*value as usize],
        _ => false,
    }
}

struct Plan {
    /// The loop: header, body and latch.
    blocks: Vec<BlockId>,
    cur: LocalId,
    stop: LocalId,
    accesses: Vec<Access>,
    /// Pairs of buffers the guard compares.
    distinct: Vec<(usize, usize)>,
    buffers: Vec<Buffer>,
    /// (block, instruction) -> buffer number, or None for a list of heap values.
    unchecked: HashMap<(BlockId, usize), Option<usize>>,
}

/// The blocks of the loop with this header, without it. None: there is another loop in it, or more than one way back.
pub(crate) fn innermost(f: &Func, header: BlockId, body: BlockId) -> Option<Vec<BlockId>> {
    // The natural loop: what the body reaches without the header, and what gets back to it.
    let reach = |from: BlockId, next: &dyn Fn(BlockId) -> Vec<BlockId>| {
        let mut seen = HashSet::from([from]);
        let mut work = vec![from];
        while let Some(b) = work.pop() {
            for s in next(b) {
                if s != header && seen.insert(s) {
                    work.push(s);
                }
            }
        }
        seen
    };
    let succ = |b: BlockId| successors(&f.blocks[b as usize].term);
    let pred = |b: BlockId| {
        (0..f.blocks.len() as BlockId)
            .filter(|p| succ(*p).contains(&b))
            .collect::<Vec<_>>()
    };
    let forward = reach(body, &succ);
    let latches: Vec<BlockId> = pred(header)
        .into_iter()
        .filter(|b| forward.contains(b))
        .collect();
    let [latch] = latches[..] else { return None };
    let back = reach(latch, &pred);
    let mut blocks: Vec<BlockId> = forward.intersection(&back).copied().collect();
    blocks.sort_unstable();
    // Innermost only: no block of the body can reach itself without passing the header.
    for b in &blocks {
        let inside: HashSet<BlockId> = succ(*b)
            .into_iter()
            .filter(|s| *s != header)
            .flat_map(|s| reach(s, &succ))
            .collect();
        if inside.contains(b) {
            return None;
        }
    }
    Some(blocks)
}

fn plan(f: &Func, header: BlockId, heap: &[bool], plain: &[bool], python: &Calls) -> Option<Plan> {
    let h = &f.blocks[header as usize];
    let Some(Inst::RangeContinues {
        dst: go,
        cur,
        stop,
        step,
    }) = h.insts.last()
    else {
        return None;
    };
    let Term::Branch {
        cond,
        then_block: body,
        ..
    } = h.term
    else {
        return None;
    };
    if cond != *go || *f.ty(*cur) != Type::Prim(Prim::I64) || h.insts.len() != 1 {
        return None;
    }

    let mut blocks = innermost(f, header, body)?;
    let insts = || {
        blocks.iter().flat_map(|b| {
            f.blocks[*b as usize]
                .insts
                .iter()
                .enumerate()
                .map(|(i, inst)| (*b, i, inst))
        })
    };
    let ok = insts().all(|(_, _, i)| match i {
        Inst::Call { func, .. } => plain[*func as usize],
        _ => harmless(i, heap) && !python.by(i, f),
    });
    if !ok {
        return None;
    }

    // Where each local is assigned in the loop.
    let mut defs: HashMap<LocalId, Vec<(BlockId, usize)>> = HashMap::new();
    for (b, i, inst) in insts() {
        if let Some(d) = def(inst) {
            defs.entry(d).or_default().push((b, i));
        }
    }
    let one_step = f.blocks.iter().flat_map(|b| &b.insts).all(|i| {
        def(i) != Some(*step)
            || matches!(
                i,
                Inst::Const {
                    value: Const::Int(1),
                    ..
                }
            )
    });
    if !one_step || defs.contains_key(stop) || defs.get(cur).is_none_or(|d| d.len() != 1) {
        return None;
    }
    // The loop variable: assigned once, a copy of `cur`, at the start of the body.
    let var = f.blocks[body as usize].insts.iter().find_map(|i| match i {
        Inst::Copy { dst, src } if src == cur && defs[dst].len() == 1 => Some(*dst),
        _ => None,
    })?;
    let look = Loop {
        f,
        defs: &defs,
        var,
        body,
    };

    let mut buffers: Vec<Buffer> = Vec::new();
    let mut unchecked = HashMap::new();
    let mut accesses = Vec::new();
    for (b, i, inst) in insts() {
        let (list, index, written) = match inst {
            Inst::ListGet { list, index, .. } => (*list, *index, false),
            Inst::ListSet { list, index, .. } => (*list, *index, true),
            _ => continue,
        };
        let Some(ix) = look.affine(index, (b, i)) else {
            continue;
        };
        // The list itself: constant in the loop, or a row `rows[j]` whose index is.
        let (outer, row) = match defs.get(&list).map(Vec::as_slice) {
            None => (list, None),
            Some([at]) if at.0 == b && at.1 < i => match &f.blocks[at.0 as usize].insts[at.1] {
                Inst::ListGet {
                    list: rows, index, ..
                } if !defs.contains_key(rows) => match look.affine(*index, *at) {
                    Some(r) if !r.has_var() => (*rows, Some(r)),
                    _ => continue,
                },
                _ => continue,
            },
            _ => continue,
        };
        let Type::List(elem) = f.ty(list) else {
            continue;
        };
        let access = Access {
            list: outer,
            row: row.clone(),
            index: ix,
        };
        if !accesses.contains(&access) {
            accesses.push(access);
        }
        let number = elem.prim().filter(|p| *p != Prim::Str).map(|_| {
            let k = buffers
                .iter()
                .position(|x| x.list == outer && x.row == row)
                .unwrap_or_else(|| {
                    buffers.push(Buffer {
                        list: outer,
                        row,
                        elem: (**elem).clone(),
                        written: false,
                    });
                    buffers.len() - 1
                });
            buffers[k].written |= written;
            k
        });
        if number.is_some() || !written {
            unchecked.insert((b, i), number);
        }
    }
    // Lists of heap values alone (a list of structs) gain little from a second copy of the loop.
    if buffers.is_empty() {
        return None;
    }
    // Buffers of different element types belong to different list types, hence different objects.
    let mut distinct = Vec::new();
    for (i, a) in buffers.iter().enumerate() {
        for (j, b) in buffers.iter().enumerate().skip(i + 1) {
            if (a.written || b.written) && a.elem == b.elem {
                distinct.push((i, j));
            }
        }
    }
    // A vector access goes through a list, not through a numbered buffer: no proof covers it.
    if insts().any(|(_, _, i)| {
        matches!(
            i,
            Inst::Vec {
                op: "load" | "store",
                ..
            }
        )
    }) {
        return None;
    }
    // A checked access that stays in the loop writes through a list the guard knows nothing about.
    let stray = insts().any(|(b, i, inst)| {
        matches!(inst, Inst::ListSet { .. }) && !unchecked.contains_key(&(b, i))
            || matches!(inst, Inst::ListGet { .. })
                && !unchecked.contains_key(&(b, i))
                && def(inst)
                    .is_some_and(|d| buffers.iter().any(|x| x.written && x.elem == *f.ty(d)))
    });
    if stray {
        return None;
    }
    blocks.insert(0, header);
    Some(Plan {
        blocks,
        cur: *cur,
        stop: *stop,
        accesses,
        distinct,
        buffers,
        unchecked,
    })
}

pub(crate) struct Loop<'a> {
    pub f: &'a Func,
    pub defs: &'a HashMap<LocalId, Vec<(BlockId, usize)>>,
    pub var: LocalId,
    pub body: BlockId,
}

impl Loop<'_> {
    /// `x`, read at `at`, as an affine function of the loop variable, or None.
    pub fn affine(&self, x: LocalId, at: (BlockId, usize)) -> Option<Ix> {
        if *self.f.ty(x) != Type::Prim(Prim::I64) {
            return None;
        }
        if x == self.var {
            // Assigned at the start of the body, which every other block comes after.
            let d = self.defs[&x][0];
            return (d.0 == self.body && (at.0 != self.body || at.1 > d.1)).then_some(Ix::Var);
        }
        let Some(d) = self.defs.get(&x) else {
            return Some(Ix::Local(x));
        };
        // One assignment in the loop, earlier in the same block: that is the value `x` has here.
        let [d] = d[..] else { return None };
        if d.0 != at.0 || d.1 >= at.1 {
            return None;
        }
        match &self.f.blocks[d.0 as usize].insts[d.1] {
            Inst::Const {
                value: Const::Int(v),
                ..
            } => Some(Ix::Const(*v as i64)),
            Inst::Copy { src, .. } => self.affine(*src, d),
            Inst::Binary { op, lhs, rhs, .. } => {
                let (a, b) = (self.affine(*lhs, d)?, self.affine(*rhs, d)?);
                match op {
                    BinOp::Add => Some(Ix::Add(Box::new(a), Box::new(b))),
                    BinOp::Sub => Some(Ix::Sub(Box::new(a), Box::new(b))),
                    // One factor has no loop variable, and no factor is a product (128 bits hold
                    // every value then).
                    BinOp::Mul if !(a.has_var() && b.has_var()) && a.is_leaf() && b.is_leaf() => {
                        Some(Ix::Mul(Box::new(a), Box::new(b)))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// Put the guard in front of the loop and append the fast copy.
fn apply(f: &mut Func, header: BlockId, plan: Plan) {
    let first = f.blocks.len() as BlockId;
    let map: HashMap<BlockId, BlockId> = plan
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, first + i as BlockId))
        .collect();
    let base = f.fast_loops.iter().map(|l| l.buffers.len()).sum::<usize>() as u32;
    let mut copy = Vec::new();
    for b in &plan.blocks {
        let old = &f.blocks[*b as usize];
        let insts = old
            .insts
            .iter()
            .enumerate()
            .map(|(i, inst)| match (plan.unchecked.get(&(*b, i)), inst) {
                (
                    Some(n),
                    Inst::ListGet {
                        dst, list, index, ..
                    },
                ) => Inst::ListGetUnchecked {
                    dst: *dst,
                    list: *list,
                    index: *index,
                    buffer: n.map(|n| base + n as u32),
                },
                (
                    Some(Some(n)),
                    Inst::ListSet {
                        list, index, value, ..
                    },
                ) => Inst::ListSetUnchecked {
                    list: *list,
                    index: *index,
                    value: *value,
                    buffer: base + *n as u32,
                },
                _ => inst.clone(),
            })
            .collect();
        let mut term = old.term.clone();
        redirect(&mut term, &map);
        copy.push(Block {
            insts,
            term,
            origin: old.origin,
        });
    }
    f.blocks.extend(copy);

    f.locals.push(Local {
        name: String::new(),
        ty: Type::Prim(Prim::Bool),
        is_temp: true,
    });
    let ok = (f.locals.len() - 1) as LocalId;
    let guard = f.blocks.len() as BlockId;
    f.blocks.push(Block {
        insts: vec![Inst::LoopGuard {
            dst: ok,
            cur: plan.cur,
            stop: plan.stop,
            accesses: plan.accesses,
            distinct: plan
                .distinct
                .iter()
                .map(|(a, b)| (plan.buffers[*a].clone(), plan.buffers[*b].clone()))
                .collect(),
        }],
        term: Term::Branch {
            cond: ok,
            then_block: map[&header],
            else_block: header,
        },
        origin: None,
    });
    // Every way into the loop goes through the guard.
    let into = HashMap::from([(header, guard)]);
    for b in 0..first {
        if !plan.blocks.contains(&b) {
            redirect(&mut f.blocks[b as usize].term, &into);
        }
    }
    f.fast_loops.push(FastLoop {
        blocks: plan.blocks.iter().map(|b| map[b]).collect(),
        first_buffer: base,
        buffers: plan.buffers,
    });
}

pub(crate) fn redirect(term: &mut Term, map: &HashMap<BlockId, BlockId>) {
    let to = |b: &mut BlockId| {
        if let Some(n) = map.get(b) {
            *b = *n;
        }
    };
    match term {
        Term::Jump(b) => to(b),
        Term::Branch {
            then_block,
            else_block,
            ..
        } => {
            to(then_block);
            to(else_block);
        }
        Term::Switch { cases, default, .. } => {
            cases.iter_mut().for_each(|(_, b)| to(b));
            to(default);
        }
        _ => {}
    }
}
