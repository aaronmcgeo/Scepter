//! Simple SIR passes. Each one is small and keeps the program's behaviour exactly; the validator
//! runs after every pass (`optimize`).
//!
//! 0. `inline_literals`: constants of the module that are plain numbers become those numbers;
//! 1. `fold_constants`: arithmetic and comparisons on constants, and branches on constants;
//! 2. `thread_and_merge`: jumps to empty blocks are redirected; a block that is the only successor
//!    of a block that jumps to it is merged into it;
//! 3. `remove_dead_blocks`: blocks that cannot be reached are deleted;
//! 4. `remove_unused`: pure instructions whose temporary is never read are deleted, and the result of
//!    a call nobody reads is dropped.

use std::collections::HashMap;

use scepter_sema::Type;
use scepter_syntax::ast::BinOp;

use scepter_ir::validate::{def, successors, term_uses, uses, validate};
use scepter_ir::{Block, Const, Func, Inst, LocalId, Program, Term};

/// Run every pass, validating the program after each one.
pub fn optimize(program: &mut Program) -> Result<(), Vec<String>> {
    inline_literals(program);
    type Pass = fn(&mut Func);
    let passes: [(&str, Pass); 5] = [
        ("fold_constants", fold_constants),
        ("remove_dead_blocks", remove_dead_blocks),
        ("thread_and_merge", thread_and_merge),
        ("remove_dead_blocks", remove_dead_blocks),
        ("remove_unused", remove_unused),
    ];
    for (name, pass) in passes {
        for f in &mut program.funcs {
            pass(f);
        }
        validate(program).map_err(|mut e| {
            e.insert(0, format!("after the pass `{name}`:"));
            e
        })?;
    }
    Ok(())
}

/// Merge and thread the blocks of one function, and remove those nothing reaches.
pub(crate) fn clean_blocks(f: &mut Func) {
    remove_dead_blocks(f);
    thread_and_merge(f);
    remove_dead_blocks(f);
}

/// A module constant that is a plain number or bool is used as that value.
fn inline_literals(program: &mut Program) {
    let globals = &program.globals;
    for inst in program
        .funcs
        .iter_mut()
        .flat_map(|f| f.blocks.iter_mut().flat_map(|b| &mut b.insts))
    {
        if let Inst::LoadGlobal { dst, id } = inst
            && let Some(value @ (Const::Int(_) | Const::Float(_) | Const::Bool(_))) =
                &globals[*id as usize].literal
        {
            *inst = Inst::Const {
                dst: *dst,
                value: value.clone(),
            };
        }
    }
}

// ---- constant folding ----

fn fold_constants(f: &mut Func) {
    for bi in 0..f.blocks.len() {
        // The constants defined by temporaries *in this block* (temporaries are assigned once).
        let mut known: HashMap<LocalId, Const> = HashMap::new();
        let mut new_insts = Vec::with_capacity(f.blocks[bi].insts.len());
        for inst in std::mem::take(&mut f.blocks[bi].insts) {
            let folded = match &inst {
                Inst::Binary {
                    dst, op, lhs, rhs, ..
                } if f.locals[*dst as usize].is_temp => match (known.get(lhs), known.get(rhs)) {
                    (Some(a), Some(b)) => {
                        fold_binary(*op, a, b, &f.locals[*lhs as usize].ty).map(|v| (*dst, v))
                    }
                    _ => None,
                },
                _ => None,
            };
            match folded {
                Some((dst, value)) => {
                    known.insert(dst, value.clone());
                    new_insts.push(Inst::Const { dst, value });
                }
                None => {
                    if let Some(d) = def(&inst) {
                        known.remove(&d); // redefined: whatever we knew about it is gone
                    }
                    if let Inst::Const { dst, value } = &inst
                        && f.locals[*dst as usize].is_temp
                    {
                        known.insert(*dst, value.clone());
                    }
                    new_insts.push(inst);
                }
            }
        }
        f.blocks[bi].insts = new_insts;
        // A branch on a known bool becomes a jump.
        if let Term::Branch {
            cond,
            then_block,
            else_block,
        } = &f.blocks[bi].term
            && let Some(Const::Bool(b)) = known.get(cond)
        {
            f.blocks[bi].term = Term::Jump(if *b { *then_block } else { *else_block });
        }
    }
}

/// The value of `a op b` when it is certain, safe and exact; None to leave the instruction alone
/// (an overflow or a division by zero must still happen at run time, with its error message).
fn fold_binary(op: BinOp, a: &Const, b: &Const, operand_ty: &Type) -> Option<Const> {
    match (a, b) {
        (Const::Int(x), Const::Int(y)) if operand_ty.is_int() => {
            let (low, high) = operand_ty.prim()?.int_range()?;
            let in_range = |v: i128| (low..=high).contains(&v).then_some(Const::Int(v));
            match op {
                BinOp::Add => in_range(x.checked_add(*y)?),
                BinOp::Sub => in_range(x.checked_sub(*y)?),
                BinOp::Mul => in_range(x.checked_mul(*y)?),
                BinOp::Eq => Some(Const::Bool(x == y)),
                BinOp::Ne => Some(Const::Bool(x != y)),
                BinOp::Lt => Some(Const::Bool(x < y)),
                BinOp::Le => Some(Const::Bool(x <= y)),
                BinOp::Gt => Some(Const::Bool(x > y)),
                BinOp::Ge => Some(Const::Bool(x >= y)),
                _ => None,
            }
        }
        (Const::Bool(x), Const::Bool(y)) => match op {
            BinOp::Eq => Some(Const::Bool(x == y)),
            BinOp::Ne => Some(Const::Bool(x != y)),
            _ => None,
        },
        _ => None,
    }
}

// ---- jump threading and block merging ----

fn thread_and_merge(f: &mut Func) {
    // 1. A jump to an empty block that only jumps on goes straight to the final target.
    let n = f.blocks.len();
    let target_of = |f: &Func, mut b: u32| {
        let mut hops = 0;
        while hops < n {
            let blk = &f.blocks[b as usize];
            match (&blk.term, blk.insts.is_empty()) {
                (Term::Jump(next), true) if *next != b => b = *next,
                _ => break,
            }
            hops += 1;
        }
        b
    };
    for bi in 0..n {
        let term = f.blocks[bi].term.clone();
        let new = match term {
            Term::Jump(t) => Term::Jump(target_of(f, t)),
            Term::Branch {
                cond,
                then_block,
                else_block,
            } => Term::Branch {
                cond,
                then_block: target_of(f, then_block),
                else_block: target_of(f, else_block),
            },
            Term::Switch {
                value,
                cases,
                default,
            } => Term::Switch {
                value,
                cases: cases
                    .into_iter()
                    .map(|(v, b)| (v, target_of(f, b)))
                    .collect(),
                default: target_of(f, default),
            },
            other => other,
        };
        f.blocks[bi].term = new;
    }
    // 2. Merge `A: ...; jump B` with B when A is B's only predecessor (and B is not the entry).
    loop {
        let mut preds = vec![0usize; f.blocks.len()];
        for b in &f.blocks {
            for s in successors(&b.term) {
                preds[s as usize] += 1;
            }
        }
        let mut merged = false;
        for a in 0..f.blocks.len() {
            let Term::Jump(b) = f.blocks[a].term else {
                continue;
            };
            let b = b as usize;
            if b != a && b != 0 && preds[b] == 1 {
                let mut tail = std::mem::replace(
                    &mut f.blocks[b],
                    Block {
                        insts: Vec::new(),
                        term: Term::Unreachable,
                        origin: None,
                    },
                );
                f.blocks[a].insts.append(&mut tail.insts);
                f.blocks[a].term = tail.term;
                merged = true;
                break; // predecessor counts changed: start over
            }
        }
        if !merged {
            break;
        }
    }
}

// ---- dead blocks ----

fn remove_dead_blocks(f: &mut Func) {
    let n = f.blocks.len();
    let mut reachable = vec![false; n];
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        if reachable[b] {
            continue;
        }
        reachable[b] = true;
        for s in successors(&f.blocks[b].term) {
            stack.push(s as usize);
        }
    }
    let mut new_id = vec![0u32; n];
    let mut next = 0;
    for (i, r) in reachable.iter().enumerate() {
        if *r {
            new_id[i] = next;
            next += 1;
        }
    }
    let old = std::mem::take(&mut f.blocks);
    for (i, mut b) in old.into_iter().enumerate() {
        if !reachable[i] {
            continue;
        }
        b.term = match b.term {
            Term::Jump(t) => Term::Jump(new_id[t as usize]),
            Term::Branch {
                cond,
                then_block,
                else_block,
            } => Term::Branch {
                cond,
                then_block: new_id[then_block as usize],
                else_block: new_id[else_block as usize],
            },
            Term::Switch {
                value,
                cases,
                default,
            } => Term::Switch {
                value,
                cases: cases
                    .into_iter()
                    .map(|(v, t)| (v, new_id[t as usize]))
                    .collect(),
                default: new_id[default as usize],
            },
            other => other,
        };
        f.blocks.push(b);
    }
}

// ---- unused results ----

/// An instruction with no effect other than writing its destination.
fn is_pure(inst: &Inst) -> bool {
    matches!(
        inst,
        Inst::Const { .. }
            | Inst::Copy { .. }
            | Inst::EnumTag { .. }
            | Inst::EnumPayload { .. }
            | Inst::LoadGlobal { .. }
            | Inst::FuncValue { .. }
            | Inst::NewEnum { .. }
            | Inst::NewStruct { .. }
            | Inst::NewList { .. }
            | Inst::GetField { .. }
            | Inst::RangeContinues { .. }
    )
}

fn remove_unused(f: &mut Func) {
    loop {
        let mut reads = vec![0usize; f.locals.len()];
        for b in &f.blocks {
            for i in &b.insts {
                for u in uses(i) {
                    reads[u as usize] += 1;
                }
            }
            for u in term_uses(&b.term) {
                reads[u as usize] += 1;
            }
        }
        let mut changed = false;
        for b in &mut f.blocks {
            let before = b.insts.len();
            let locals = &f.locals;
            b.insts.retain(|i| match def(i) {
                // Only temporaries: a variable might be read through another path of the program
                // text that this count already includes, but keeping variables is the safe choice.
                Some(d) if is_pure(i) && locals[d as usize].is_temp && reads[d as usize] == 0 => {
                    false
                }
                _ => true,
            });
            changed |= b.insts.len() != before;
            for i in &mut b.insts {
                match i {
                    Inst::Call { dst, .. } | Inst::Builtin { dst, .. } => {
                        if let Some(d) = *dst
                            && locals[d as usize].is_temp
                            && reads[d as usize] == 0
                        {
                            *dst = None;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Jump to `to` instead of `from`.
pub(crate) fn redirect(term: &mut Term, from: u32, to: u32) {
    let go = |b: &mut u32| {
        if *b == from {
            *b = to;
        }
    };
    match term {
        Term::Jump(b) => go(b),
        Term::Branch {
            then_block,
            else_block,
            ..
        } => {
            go(then_block);
            go(else_block);
        }
        Term::Switch { cases, default, .. } => {
            cases.iter_mut().for_each(|(_, b)| go(b));
            go(default);
        }
        _ => {}
    }
}
