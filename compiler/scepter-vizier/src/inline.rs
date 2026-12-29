//! Inlining: a call replaced by the body of the function. `grad` does it to everything it
//! differentiates, and small tensor functions (`relu`, `gelu` ...) are inlined so that their operations
//! can fuse with those around them.

use std::collections::HashMap;

use scepter_ir::validate::successors;
use scepter_ir::{Block, Func, FuncId, Inst, LocalId, Program, Runs, Term};
use scepter_sema::shapes::{self, Solver};
use scepter_sema::{Dim, Type};

/// Visit every local an instruction names.
pub(crate) fn map_locals(inst: &mut Inst, f: &mut dyn FnMut(&mut LocalId)) {
    let mut all = |v: &mut Vec<LocalId>| v.iter_mut().for_each(&mut *f);
    match inst {
        Inst::Const { dst, .. }
        | Inst::NewMap { dst }
        | Inst::LoadGlobal { dst, .. }
        | Inst::FuncValue { dst, .. } => f(dst),
        Inst::Copy { dst, src }
        | Inst::Unary { dst, src, .. }
        | Inst::Convert { dst, src, .. }
        | Inst::EnumTag { dst, src }
        | Inst::EnumPayload { dst, src, .. }
        | Inst::Move { dst, src }
        | Inst::GetField { dst, obj: src, .. }
        | Inst::ListCopy { dst, list: src }
        | Inst::StrAppend { dst, rhs: src } => {
            f(dst);
            f(src);
        }
        Inst::Binary { dst, lhs, rhs, .. }
        | Inst::Wrapping { dst, lhs, rhs, .. }
        | Inst::Suspect {
            marks: dst,
            lhs,
            rhs,
            ..
        }
        | Inst::MapGet {
            dst,
            map: lhs,
            key: rhs,
            ..
        }
        | Inst::ListGet {
            dst,
            list: lhs,
            index: rhs,
            ..
        }
        | Inst::ListGetUnchecked {
            dst,
            list: lhs,
            index: rhs,
            ..
        }
        | Inst::MapSet {
            map: dst,
            key: lhs,
            value: rhs,
        }
        | Inst::ListSet {
            list: dst,
            index: lhs,
            value: rhs,
            ..
        }
        | Inst::ListSetUnchecked {
            list: dst,
            index: lhs,
            value: rhs,
            ..
        } => {
            f(dst);
            f(lhs);
            f(rhs);
        }
        Inst::SetField { obj, value, .. } | Inst::ListAppend { list: obj, value } => {
            f(obj);
            f(value);
        }
        Inst::Builtin { dst, args, .. }
        | Inst::Call { dst, args, .. }
        | Inst::Vec { dst, args, .. }
        | Inst::Tensor { dst, args, .. } => {
            all(args);
            dst.iter_mut().for_each(f);
        }
        Inst::ListMethod {
            dst, list, args, ..
        }
        | Inst::MapMethod {
            dst,
            map: list,
            args,
            ..
        } => {
            all(args);
            f(dst);
            f(list);
        }
        Inst::Intrinsic { dst, args, .. }
        | Inst::Py { dst, args, .. }
        | Inst::TensorUpdate { dst, args, .. }
        | Inst::NewStruct {
            dst, fields: args, ..
        }
        | Inst::NewList { dst, elems: args }
        | Inst::NewEnum {
            dst, payload: args, ..
        } => {
            all(args);
            f(dst);
        }
        Inst::Kernel {
            dst, args, scalars, ..
        } => {
            all(args);
            all(scalars);
            f(dst);
        }
        Inst::StoreGlobal { src, .. }
        | Inst::Dup { src }
        | Inst::Drop { src }
        | Inst::Forget { src } => f(src),
        // Made later (overflow.rs)
        Inst::IndexFits { dst, cur, stop, .. } | Inst::PieceEnd { dst, cur, stop, .. } => {
            f(dst);
            f(cur);
            f(stop);
        }
        Inst::SumFits {
            dst,
            start,
            sizes,
            from,
            to,
            ..
        } => [dst, start, sizes, from, to].into_iter().for_each(f),
        Inst::RangeContinues {
            dst,
            cur,
            stop,
            step,
        }
        | Inst::RangeAdvance {
            dst,
            cur,
            stop,
            step,
        } => {
            f(dst);
            f(cur);
            f(stop);
            f(step);
        }
        Inst::LoopGuard {
            dst,
            cur,
            stop,
            distinct,
            ..
        } => {
            // Only `par for` makes these before the memory passes, without rows or accesses.
            f(dst);
            f(cur);
            f(stop);
            for (a, b) in distinct {
                f(&mut a.list);
                f(&mut b.list);
            }
        }
    }
}

fn map_blocks(term: &mut Term, f: &dyn Fn(u32) -> u32) {
    match term {
        Term::Jump(b) => *b = f(*b),
        Term::Branch {
            then_block,
            else_block,
            ..
        } => {
            *then_block = f(*then_block);
            *else_block = f(*else_block);
        }
        Term::Switch { cases, default, .. } => {
            for (_, b) in cases {
                *b = f(*b);
            }
            *default = f(*default);
        }
        _ => {}
    }
}

/// Replace the call at instruction `i` of block `b` of `f` by the body of `callee`.
pub(crate) fn inline_call(f: &mut Func, b: usize, i: usize, callee: &Func) {
    let Inst::Call { dst, args, .. } = f.blocks[b].insts[i].clone() else {
        return;
    };
    let locals = f.locals.len() as LocalId;
    let first = f.blocks.len() as u32;
    let after = first + callee.blocks.len() as u32;

    // The names of the callee's sizes: what the arguments say, or names of their own.
    let mut solver = Solver::default();
    for (p, a) in callee.params.iter().zip(&args) {
        if let (Type::Tensor { dims: want, .. }, Type::Tensor { dims: have, .. }) =
            (callee.ty(*p), f.ty(*a))
        {
            let _ = solver.unify(want, have); // the program checks what is not known here
        }
    }
    let rename = |s: &[Dim]| -> Vec<Dim> {
        let mut out = Vec::new();
        for d in s {
            let known = solver.apply(std::slice::from_ref(d));
            match (d, known.as_slice()) {
                (Dim::Name(n), [Dim::Dyn]) => out.push(Dim::Name(format!("{n}@{first}"))),
                (Dim::Rest(n), [Dim::Rest(r)]) if r == "?" && n != "?" => {
                    out.push(Dim::Rest(format!("{n}@{first}")));
                }
                _ => out.extend(known),
            }
        }
        if out.iter().filter(|d| matches!(d, Dim::Rest(_))).count() > 1 {
            return shapes::unknown();
        }
        out
    };
    for l in &callee.locals {
        let mut l = l.clone();
        if matches!(l.ty, Type::Tensor { .. }) {
            l.ty = shapes::map_dims(&l.ty, &rename);
        }
        f.locals.push(l);
    }

    let rest = f.blocks[b].insts.split_off(i + 1);
    f.blocks[b].insts.pop();
    for (p, a) in callee.params.iter().zip(&args) {
        f.blocks[b].insts.push(Inst::Copy {
            dst: p + locals,
            src: *a,
        });
    }
    let end = std::mem::replace(&mut f.blocks[b].term, Term::Jump(first));
    for block in &callee.blocks {
        let mut block = block.clone();
        for inst in &mut block.insts {
            map_locals(inst, &mut |l| *l += locals);
        }
        map_blocks(&mut block.term, &|b| b + first);
        match &mut block.term {
            Term::Branch { cond: v, .. } | Term::Switch { value: v, .. } => *v += locals,
            Term::Return(v) => {
                if let (Some(v), Some(d)) = (v, dst) {
                    block.insts.push(Inst::Copy {
                        dst: d,
                        src: *v + locals,
                    });
                }
                block.term = Term::Jump(after);
            }
            _ => {}
        }
        f.blocks.push(block);
    }
    f.blocks.push(Block {
        insts: rest,
        term: end,
        origin: f.blocks[b].origin, // it runs as often as what was in front of the call
    });
    if callee.grad_of.is_some() && f.grad_of.is_none() {
        f.grad_of = callee.grad_of.clone();
    }
}

/// The functions that can call themselves, directly or through others.
pub(crate) fn recursive(program: &Program) -> Vec<bool> {
    let calls: Vec<Vec<FuncId>> = program.funcs.iter().map(callees).collect();
    let reaches = |from: usize| {
        let mut seen = vec![false; calls.len()];
        let mut work = calls[from].clone();
        while let Some(f) = work.pop() {
            if f as usize == from {
                return true;
            }
            if !std::mem::replace(&mut seen[f as usize], true) {
                work.extend(&calls[f as usize]);
            }
        }
        false
    };
    (0..calls.len()).map(reaches).collect()
}

pub(crate) fn callees(f: &Func) -> Vec<FuncId> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| match i {
            Inst::Call { func, .. } => Some(*func),
            _ => None,
        })
        .collect()
}

/// Inline functions without control flow that compute with tensors into their callers.
pub fn inline_small(program: &mut Program) {
    let recursive = recursive(program);
    let mut small: HashMap<FuncId, Func> = HashMap::new();
    for (i, f) in program.funcs.iter().enumerate() {
        let tensors = f
            .params
            .iter()
            .any(|p| matches!(f.ty(*p), Type::Tensor { .. }));
        let short = f.blocks.len() == 1 && f.blocks[0].insts.len() <= 40;
        let plain = !f.par_body && f.grad_of.is_none() && i as u32 != program.main;
        if tensors && short && !recursive[i] && plain {
            small.insert(i as FuncId, f.clone());
        }
    }
    // An error leaves a guarded function in the middle: nothing may be held there but the arguments, which are not its own.
    for f in program.funcs.iter_mut().filter(|f| f.runs != Runs::Guarded) {
        for _ in 0..4 {
            let site = |f: &Func| {
                f.blocks.iter().enumerate().find_map(|(b, block)| {
                    let i = block.insts.iter().position(
                        |i| matches!(i, Inst::Call { func, .. } if small.contains_key(func)),
                    )?;
                    Some((b, i))
                })
            };
            let mut any = false;
            while let Some((b, i)) = site(f) {
                let Inst::Call { func, .. } = f.blocks[b].insts[i] else {
                    break;
                };
                inline_call(f, b, i, &small[&func]);
                any = true;
            }
            if !any {
                break;
            }
            crate::simplify::clean_blocks(f);
        }
    }
}

/// Library functions (`orb.*`) that nothing reaches get an empty body, so that nobody compiles them.
pub fn drop_unused(program: &mut Program) {
    let mut reached = vec![false; program.funcs.len()];
    let is_library = |name: &str| name.starts_with("orb.");
    // The program's own functions stay, and so does what they call.
    let mut work: Vec<FuncId> = (0..program.funcs.len() as FuncId)
        .filter(|f| !is_library(&program.funcs[*f as usize].name))
        .collect();
    while let Some(f) = work.pop() {
        for c in callees(&program.funcs[f as usize]) {
            if !std::mem::replace(&mut reached[c as usize], true) {
                work.push(c);
            }
        }
    }
    for (f, reached) in program.funcs.iter_mut().zip(reached) {
        if !reached && is_library(&f.name) {
            f.locals.truncate(f.params.len());
            f.blocks = vec![Block {
                insts: vec![],
                term: Term::Unreachable,
                origin: None,
            }];
        }
    }
}

/// The blocks that can reach themselves.
pub(crate) fn in_loop(blocks: &[Block]) -> Vec<bool> {
    (0..blocks.len())
        .map(|start| {
            let mut seen = vec![false; blocks.len()];
            let mut work = successors(&blocks[start].term);
            while let Some(b) = work.pop() {
                if b as usize == start {
                    return true;
                }
                if !std::mem::replace(&mut seen[b as usize], true) {
                    work.extend(successors(&blocks[b as usize].term));
                }
            }
            false
        })
        .collect()
}
