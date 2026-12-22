//! Atom Economy, layer 1: insert precise reference counting (`dup`, `drop`, `move`) into SIR.
//!
//! Every local of a heap type ("RC type": `str`, lists, structs, and enums, `Option` or `Result`
//! that can hold one) **owns** one reference while it holds a value. The rules:
//!
//! - A value made by an instruction (`new`, a call, a string concatenation, `str(x)` ...) arrives
//!   with its own reference: the destination simply takes it.
//! - A value **read** out of something else (a field, a list item, an enum payload, a constant, or
//!   another local with `x = y`) is a second name for an existing object: it gets a `dup`.
//! - A value **stored** into something (a struct field, a list, an enum, a constant) gets a `dup`:
//!   the container holds a reference of its own.
//! - Before a local is overwritten, its old value is dropped. At every `return` all locals are
//!   dropped; the returned value was dup'd first, so the caller receives one reference.
//! - Arguments are lent to the callee: a function `dup`s its parameters on entry, so every local
//!   is owned and the rule "drop everything at return" is uniform. (Layer 2, borrow inference,
//!   removes the pairs this creates for parameters that are only read.)
//!
//! A `drop` empties the local, so dropping again (at the next overwrite or at `return`) is a no-op.
//! Run-time errors end the program without dropping anything.

use std::collections::HashSet;

use scepter_sema::{Prim, Type};

use crate::sir::{Builtin, Func, Inst, Local, LocalId, Program, Term};
use crate::validate::{def, uses};

/// Does a value of `ty` hold (or contain) a counted heap reference?
pub fn needs_rc(ty: &Type, program: &Program) -> bool {
    let mut visiting = HashSet::new();
    needs(ty, program, &mut visiting)
}

fn needs(ty: &Type, program: &Program, visiting: &mut HashSet<String>) -> bool {
    match ty {
        Type::Prim(Prim::Str) | Type::List(_) | Type::Dict(..) | Type::Set(_) | Type::Struct(_) => {
            true
        }
        Type::Option(e) => needs(e, program, visiting),
        Type::Result(a, b) => needs(a, program, visiting) || needs(b, program, visiting),
        Type::Enum(name) => {
            // An enum that contains itself is stored through a box, which is a heap object.
            if !visiting.insert(name.clone()) {
                return true;
            }
            let found = program
                .enums
                .iter()
                .find(|e| &e.name == name)
                .is_some_and(|e| {
                    e.variants
                        .iter()
                        .flat_map(|(_, p)| p)
                        .any(|p| needs(p, program, visiting))
                });
            visiting.remove(name);
            found
        }
        _ => false,
    }
}

/// Insert `dup`, `drop` and `move` in every function of the program (layer 1 only).
pub fn insert_rc(program: &mut Program) {
    insert_rc_with(program, false);
}

/// The heap parameters that the function never assigns: with `borrow`, they are not `dup`'d on entry
/// or dropped at return, because the caller keeps its reference for the whole call.
pub fn borrowed_params(f: &Func, program: &Program) -> Vec<LocalId> {
    f.params
        .iter()
        .copied()
        .filter(|p| needs_rc(f.ty(*p), program))
        .filter(|p| {
            !f.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| def(i) == Some(*p))
        })
        .collect()
}

/// `insert_rc`, optionally with borrowed parameters (layer 2, see `rc_opt`).
pub fn insert_rc_with(program: &mut Program, borrow: bool) {
    let funcs = std::mem::take(&mut program.funcs);
    let rets: Vec<Type> = funcs.iter().map(|f| f.ret.clone()).collect();
    let mut out = Vec::with_capacity(funcs.len());
    for mut f in funcs {
        let borrowed = if borrow {
            borrowed_params(&f, program)
        } else {
            vec![]
        };
        rc_func(&mut f, program, &rets, &borrowed);
        out.push(f);
    }
    program.funcs = out;
}

/// Values an instruction stores into a container (they get a `dup` first).
fn stored(inst: &Inst) -> Vec<LocalId> {
    match inst {
        Inst::NewStruct { fields, .. } => fields.clone(),
        Inst::NewList { elems, .. } => elems.clone(),
        Inst::NewEnum { payload, .. } => payload.clone(),
        Inst::SetField { value, .. }
        | Inst::ListSet { value, .. }
        | Inst::ListAppend { value, .. } => {
            vec![*value]
        }
        Inst::StoreGlobal { src, .. } => vec![*src],
        Inst::ListMethod { method, args, .. } if method == "insert" => vec![args[1]],
        Inst::MapSet { key, value, .. } => vec![*key, *value],
        Inst::MapMethod { method, args, .. } if method == "add" => vec![args[0]],
        _ => vec![],
    }
}

/// Instructions whose result is a borrowed read of something else (it gets a `dup` after).
fn borrows(inst: &Inst) -> bool {
    matches!(
        inst,
        Inst::GetField { .. }
            | Inst::ListGet { .. }
            | Inst::ListGetUnchecked { .. }
            | Inst::EnumPayload { .. }
            | Inst::LoadGlobal { .. }
            | Inst::MapGet { .. }
    )
}

fn set_def(inst: &mut Inst, new: LocalId) {
    match inst {
        Inst::Const { dst, .. }
        | Inst::Copy { dst, .. }
        | Inst::Unary { dst, .. }
        | Inst::Binary { dst, .. }
        | Inst::Convert { dst, .. }
        | Inst::NewStruct { dst, .. }
        | Inst::GetField { dst, .. }
        | Inst::NewList { dst, .. }
        | Inst::ListGet { dst, .. }
        | Inst::ListCopy { dst, .. }
        | Inst::ListGetUnchecked { dst, .. }
        | Inst::NewEnum { dst, .. }
        | Inst::EnumTag { dst, .. }
        | Inst::EnumPayload { dst, .. }
        | Inst::LoadGlobal { dst, .. }
        | Inst::FuncValue { dst, .. }
        | Inst::RangeContinues { dst, .. }
        | Inst::RangeAdvance { dst, .. }
        | Inst::Intrinsic { dst, .. }
        | Inst::ListMethod { dst, .. }
        | Inst::NewMap { dst }
        | Inst::MapGet { dst, .. }
        | Inst::MapMethod { dst, .. }
        | Inst::Move { dst, .. } => *dst = new,
        Inst::Builtin { dst, .. } | Inst::Call { dst, .. } => *dst = Some(new),
        _ => {}
    }
}

fn rc_func(f: &mut Func, program: &Program, rets: &[Type], borrowed: &[LocalId]) {
    let heap: Vec<bool> = f.locals.iter().map(|l| needs_rc(&l.ty, program)).collect();
    let mut heap = heap;
    let new_temp = |locals: &mut Vec<Local>, heap: &mut Vec<bool>, ty: Type| -> LocalId {
        heap.push(true);
        locals.push(Local {
            name: String::new(),
            ty,
            is_temp: true,
        });
        (locals.len() - 1) as LocalId
    };

    for bi in 0..f.blocks.len() {
        let old = std::mem::take(&mut f.blocks[bi].insts);
        let mut out = Vec::with_capacity(old.len() * 2);
        if bi == 0 {
            for p in &f.params {
                if heap[*p as usize] && !borrowed.contains(p) {
                    out.push(Inst::Dup { src: *p });
                }
            }
        }
        for mut inst in old {
            // `s = append s, x` gives up the old `s` and makes a new owned value: no count changes.
            if matches!(inst, Inst::StrAppend { .. }) {
                out.push(inst);
                continue;
            }
            // `x = y`: a second reference to y's object.
            if let Inst::Copy { dst, src } = inst
                && heap[dst as usize]
            {
                if dst != src {
                    out.push(Inst::Dup { src });
                    out.push(Inst::Drop { src: dst });
                    out.push(Inst::Copy { dst, src });
                }
                continue;
            }
            for v in stored(&inst) {
                if heap[v as usize] {
                    out.push(Inst::Dup { src: v });
                }
            }
            // A result that nobody keeps must still be dropped.
            let unused_heap_result = match &inst {
                Inst::Call {
                    dst: None, func, ..
                } => {
                    let ret = &rets[*func as usize];
                    needs_rc(ret, program).then(|| ret.clone())
                }
                Inst::Builtin {
                    dst: None,
                    which: Builtin::Str,
                    ..
                } => Some(Type::Prim(Prim::Str)),
                _ => None,
            };
            if let Some(ty) = unused_heap_result {
                let t = new_temp(&mut f.locals, &mut heap, ty);
                set_def(&mut inst, t);
                out.push(inst);
                out.push(Inst::Drop { src: t });
                continue;
            }
            match def(&inst) {
                Some(d) if heap[d as usize] => {
                    let borrowed = borrows(&inst);
                    if uses(&inst).contains(&d) {
                        // `s = s + x`: compute into a fresh local, then replace the old value.
                        let ty = f.locals[d as usize].ty.clone();
                        let t = new_temp(&mut f.locals, &mut heap, ty);
                        set_def(&mut inst, t);
                        out.push(inst);
                        if borrowed {
                            out.push(Inst::Dup { src: t });
                        }
                        out.push(Inst::Drop { src: d });
                        out.push(Inst::Move { dst: d, src: t });
                    } else {
                        out.push(Inst::Drop { src: d });
                        out.push(inst);
                        if borrowed {
                            out.push(Inst::Dup { src: d });
                        }
                    }
                }
                _ => out.push(inst),
            }
        }
        f.blocks[bi].insts = out;
    }

    // Every return drops every local. A returned value is first moved into a fresh local that is
    // not dropped: its reference goes to the caller.
    let all: Vec<LocalId> = (0..f.locals.len() as LocalId)
        .filter(|l| heap[*l as usize] && !borrowed.contains(l))
        .collect();
    for bi in 0..f.blocks.len() {
        let Term::Return(value) = f.blocks[bi].term.clone() else {
            continue;
        };
        let mut ret = value;
        if let Some(v) = value
            && heap[v as usize]
        {
            let ty = f.locals[v as usize].ty.clone();
            let t = new_temp(&mut f.locals, &mut heap, ty);
            if borrowed.contains(&v) {
                // The caller's reference stays with the caller; the result needs one of its own.
                f.blocks[bi].insts.push(Inst::Dup { src: v });
            }
            f.blocks[bi].insts.push(Inst::Move { dst: t, src: v });
            ret = Some(t);
        }
        for l in &all {
            f.blocks[bi].insts.push(Inst::Drop { src: *l });
        }
        f.blocks[bi].term = Term::Return(ret);
    }
}
