//! Atom Economy, layer 2: make most reference counting disappear (P3-M3, docs/memory-model.md).
//!
//! `atom_economy` runs the whole memory pipeline on an optimized program:
//!
//! 0. `for x in xs` walks over `xs` itself instead of a snapshot when nothing the function runs can
//!    change a list of that type;
//! 1. before counting: `s = s + x` on strings becomes `s = append s, x` (in place when unique), and
//!    escape analysis puts structs that never outlive their function on the stack;
//! 2. `insert_rc` with **borrowed parameters** (a parameter that is never assigned is lent by the
//!    caller: no `dup` on entry, no `drop` at return);
//!    **quiet functions** (they only look at heap values: nothing they run can free, store or make
//!    one) get no counting at all;
//! 3. after counting, on each function: **borrowed reads** (a value read out of a container and only
//!    looked at, while nothing can free the container, needs no `dup`/`drop`), **ownership
//!    transfer** at a value's last use (the `dup` for a store or a copy is dropped and the local is
//!    forgotten instead: a move), and **empty-drop removal** (a `drop` of a local that is known to be
//!    empty disappears; every local starts empty).
//!
//!    **Early drops**: a value is freed right after its last use, not at the end of the function;
//! 4. **bounds-check hoisting** (`loops.rs`), which needs loops free of counting.
//!
//! Every step keeps the layer-1 invariant: a heap local owns exactly one reference while it holds a
//! value, except borrowed parameters and borrowed reads, which own none and are never dropped.

use scepter_sema::{Prim, Type};
use scepter_syntax::ast::BinOp;

use scepter_ir::needs_rc;

use crate::python::Calls;
use crate::rc::{borrowed_params, insert_rc_with};
use scepter_ir::validate::{def, successors, term_uses, uses};
use scepter_ir::{Builtin, Func, Inst, LocalId, Program};

/// The memory pipeline: reference counting, plus the layer-2 optimizations when `optimize` is set.
pub fn atom_economy(program: &mut Program, optimize: bool) {
    let python = Calls::of(program);
    let mut quiet = vec![false; program.funcs.len()];
    if optimize {
        share_snapshots(program, &python);
        str_append(program);
        mark_stack(program);
        quiet = quiet_funcs(program, &python);
    }
    insert_rc_with(program, optimize, &quiet);
    if optimize {
        let borrowed: Vec<Vec<LocalId>> = program
            .funcs
            .iter()
            .map(|f| borrowed_params(f, program))
            .collect();
        let heap: Vec<Vec<bool>> = program
            .funcs
            .iter()
            .map(|f| f.locals.iter().map(|l| needs_rc(&l.ty, program)).collect())
            .collect();
        let cyclic: Vec<Vec<bool>> = program
            .funcs
            .iter()
            .map(|f| f.locals.iter().map(|l| may_cycle(&l.ty, program)).collect())
            .collect();
        for (fi, f) in program.funcs.iter_mut().enumerate() {
            // Each round can unblock the next: a read that becomes borrowed leaves a `drop` of an
            // empty local, which no longer stands between an earlier read and its uses.
            for _ in 0..4 {
                let before = f.blocks.clone();
                drop_empty(f);
                borrowed_reads(f, &heap[fi], &quiet, &python);
                if f.blocks == before {
                    break;
                }
            }
            transfers(f, &heap[fi], &borrowed[fi], &cyclic[fi]);
            if !quiet[fi] {
                early_drops(f, &heap[fi], &borrowed[fi]);
            }
            drop_empty(f);
        }
        crate::loops::hoist_checks(program, &python);
    }
    reuse_buffers(program);
}

/// An operand of a kernel that is dropped right after it: its buffer may take the result.
fn reuse_buffers(program: &mut Program) {
    for b in program.funcs.iter_mut().flat_map(|f| &mut f.blocks) {
        for i in 0..b.insts.len() {
            let dropped: Vec<LocalId> = b.insts[i + 1..]
                .iter()
                .map_while(|x| match x {
                    Inst::Drop { src } => Some(*src),
                    _ => None,
                })
                .collect();
            if let Inst::Kernel { args, reuse, .. } = &mut b.insts[i] {
                for (k, a) in args.iter().enumerate() {
                    *reuse |= u32::from(dropped.contains(a)) << k;
                }
            }
        }
    }
}

// ---- before counting ----

/// `for x in xs` copies `xs` first, so that the body may change it. When nothing that runs while the
/// copy is in use (calls included) changes a list of that type, the copy is just another name.
pub(crate) fn share_snapshots(program: &mut Program, python: &Calls) {
    // Lists of any type can change: `Type::Error` stands for that.
    let mut changes: Vec<Vec<Type>> = vec![vec![]; program.funcs.len()];
    loop {
        let mut grew = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let mut set = changes[fi].clone();
            for inst in f.blocks.iter().flat_map(|b| &b.insts) {
                let new: Vec<Type> = match inst {
                    Inst::ListAppend { list, .. }
                    | Inst::ListSet { list, .. }
                    | Inst::ListMethod { list, .. } => vec![f.ty(*list).clone()],
                    Inst::Call { func, .. } => changes[*func as usize].clone(),
                    _ if python.by(inst, f) => vec![Type::Error],
                    _ => continue,
                };
                for t in new {
                    if !set.contains(&t) {
                        set.push(t);
                    }
                }
            }
            grew |= set.len() != changes[fi].len();
            changes[fi] = set;
        }
        if !grew {
            break;
        }
    }
    for f in &mut program.funcs {
        let live = live_out(f);
        let changes_list = |inst: &Inst, ty: &Type| match inst {
            Inst::ListAppend { list, .. }
            | Inst::ListSet { list, .. }
            | Inst::ListMethod { list, .. } => f.ty(*list) == ty,
            Inst::Call { func, .. } => {
                let all = &changes[*func as usize];
                all.contains(ty) || all.contains(&Type::Error)
            }
            _ => python.by(inst, f),
        };
        let mut shared = Vec::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, inst) in b.insts.iter().enumerate() {
                let Inst::ListCopy { dst, list } = inst else {
                    continue;
                };
                let ty = f.ty(*list);
                let used_in = |b: usize| f.blocks[b].insts.iter().any(|i| uses(i).contains(dst));
                let clash = f.blocks.iter().enumerate().any(|(k, other)| {
                    let from = if k == bi { ii + 1 } else { 0 };
                    (k == bi || live[k][*dst as usize] || used_in(k))
                        && other.insts[from..].iter().any(|i| changes_list(i, ty))
                });
                if !clash {
                    shared.push((bi, ii, *dst, *list));
                }
            }
        }
        for (bi, ii, dst, src) in shared {
            f.blocks[bi].insts[ii] = Inst::Copy { dst, src };
        }
    }
}

/// The functions that only look at heap values. While one runs nothing is freed, so everything its
/// caller could reach stays alive and no local needs a reference of its own. Solved over the whole
/// program: start optimistic, remove until nothing changes.
fn quiet_funcs(program: &Program, python: &Calls) -> Vec<bool> {
    let heap: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| f.locals.iter().map(|l| needs_rc(&l.ty, program)).collect())
        .collect();
    let mut quiet = vec![true; program.funcs.len()];
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            let is_heap = |l: LocalId| heap[fi][l as usize];
            let ok = |inst: &Inst| match inst {
                _ if python.by(inst, f) => false,
                Inst::Copy { .. }
                | Inst::Const { .. }
                | Inst::GetField { .. }
                | Inst::ListGet { .. }
                | Inst::ListGetUnchecked { .. }
                | Inst::EnumPayload { .. }
                | Inst::LoadGlobal { .. }
                | Inst::MapGet { .. } => true, // names for objects that are held elsewhere
                Inst::Call { func, dst, .. } => {
                    quiet[*func as usize]
                        && !needs_rc(&program.funcs[*func as usize].ret, program)
                        && dst.is_none_or(|d| !is_heap(d))
                }
                Inst::ListMethod { method, .. } => method == "index" || method == "contains",
                Inst::MapMethod { method, .. } => method == "contains",
                Inst::MapSet { .. }
                | Inst::StrAppend { .. }
                | Inst::TensorUpdate { .. }
                | Inst::NewMap { .. } => false,
                Inst::ListCopy { .. } => false,
                Inst::Builtin {
                    dst: None,
                    which: Builtin::Str,
                    ..
                } => false,
                _ => {
                    !stored(inst).into_iter().any(is_heap) && def(inst).is_none_or(|d| !is_heap(d))
                }
            };
            if quiet[fi] && !f.blocks.iter().flat_map(|b| &b.insts).all(ok) {
                quiet[fi] = false;
                changed = true;
            }
        }
        if !changed {
            return quiet;
        }
    }
}

/// `s = s + x`, and `t = s + x; s = t` (`t` a temporary used only there), on strings become
/// `s = append s, x`.
fn str_append(program: &mut Program) {
    for f in &mut program.funcs {
        let mut reads = vec![0usize; f.locals.len()];
        for b in &f.blocks {
            for u in b.insts.iter().flat_map(uses).chain(term_uses(&b.term)) {
                reads[u as usize] += 1;
            }
        }
        let str_ty = Type::Prim(Prim::Str);
        for bi in 0..f.blocks.len() {
            for inst in &mut f.blocks[bi].insts {
                if let Inst::Binary {
                    dst,
                    op: BinOp::Add,
                    lhs,
                    rhs,
                    ..
                } = inst
                    && dst == lhs
                    && f.locals[*dst as usize].ty == str_ty
                {
                    *inst = Inst::StrAppend {
                        dst: *dst,
                        rhs: *rhs,
                    };
                }
            }
            let mut i = 0;
            while i + 1 < f.blocks[bi].insts.len() {
                let insts = &f.blocks[bi].insts;
                if let (
                    Inst::Binary {
                        dst: t,
                        op: BinOp::Add,
                        lhs,
                        rhs,
                        ..
                    },
                    Inst::Copy { dst: s, src },
                ) = (&insts[i], &insts[i + 1])
                    && src == t
                    && lhs == s
                    && rhs != t
                    && f.locals[*t as usize].is_temp
                    && reads[*t as usize] == 1
                    && *f.ty(*s) == str_ty
                {
                    let (s, r) = (*s, *rhs);
                    f.blocks[bi].insts[i] = Inst::StrAppend { dst: s, rhs: r };
                    f.blocks[bi].insts.remove(i + 1);
                }
                i += 1;
            }
        }
    }
}

/// Escape analysis: a struct made by `new` whose local is only read from, written into, printed
/// or lent to parameters that do not escape either never outlives the function: it goes on the
/// stack. Parameters are solved together over the whole program (start optimistic, remove until
/// nothing changes).
fn mark_stack(program: &mut Program) {
    let mut lent: Vec<Vec<bool>> = program
        .funcs
        .iter()
        .map(|f| {
            f.params
                .iter()
                .map(|p| matches!(f.ty(*p), Type::Struct(_)))
                .collect()
        })
        .collect();
    loop {
        let mut changed = false;
        for (fi, f) in program.funcs.iter().enumerate() {
            for (k, p) in f.params.iter().enumerate() {
                if lent[fi][k] && escapes(f, *p, true, &[], &lent) {
                    lent[fi][k] = false;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    for f in &mut program.funcs {
        let in_loop = loop_blocks(f);
        let mut stack = Vec::new(); // (block, instruction)
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, inst) in b.insts.iter().enumerate() {
                let Inst::NewStruct { dst, .. } = inst else {
                    continue;
                };
                let aliases = aliases(f, *dst);
                // A site in a loop runs again while a copy may still point at its slot: there,
                // only an object that is never copied (dropped before its local is reassigned)
                // can live on the stack.
                // shortcut: loop sites with copies stay on the heap; per-iteration liveness of the
                // copies would let them move too (P3-M8 if benchmarks need it).
                let ok = (!in_loop[bi] || aliases.len() == 1)
                    && aliases
                        .iter()
                        .all(|a| !f.params.contains(a) && !escapes(f, *a, false, &aliases, &lent));
                if ok {
                    stack.push((bi, ii));
                }
            }
        }
        for (bi, ii) in stack {
            if let Inst::NewStruct { on_stack, .. } = &mut f.blocks[bi].insts[ii] {
                *on_stack = true;
            }
        }
    }
}

/// `x` and every local that gets its value by a copy (or move) from one of them.
fn aliases(f: &Func, x: LocalId) -> Vec<LocalId> {
    let mut set = vec![x];
    loop {
        let before = set.len();
        for inst in f.blocks.iter().flat_map(|b| &b.insts) {
            if let Inst::Copy { dst, src } | Inst::Move { dst, src } = inst
                && set.contains(src)
                && !set.contains(dst)
            {
                set.push(*dst);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

/// The blocks that are part of a loop (they can reach themselves).
fn loop_blocks(f: &Func) -> Vec<bool> {
    (0..f.blocks.len())
        .map(|start| {
            let mut seen = vec![false; f.blocks.len()];
            let mut work: Vec<u32> = successors(&f.blocks[start].term);
            while let Some(b) = work.pop() {
                if b as usize == start {
                    return true;
                }
                if !std::mem::replace(&mut seen[b as usize], true) {
                    work.extend(successors(&f.blocks[b as usize].term));
                }
            }
            false
        })
        .collect()
}

/// Can a reference to the object in `x` outlive this function call? `param`: `x` is a parameter,
/// which must also never be assigned. Copies into `aliases` are checked by the caller.
fn escapes(f: &Func, x: LocalId, param: bool, aliases: &[LocalId], lent: &[Vec<bool>]) -> bool {
    for b in &f.blocks {
        if term_uses(&b.term).contains(&x) {
            return true; // returned
        }
        for inst in &b.insts {
            if param && def(inst) == Some(x) {
                return true;
            }
            if !uses(inst).contains(&x) {
                continue;
            }
            let ok = match inst {
                Inst::GetField { .. } => true,
                Inst::Copy { dst, .. } | Inst::Move { dst, .. } => aliases.contains(dst),
                Inst::SetField { obj, value, .. } => *obj == x && *value != x,
                Inst::Builtin { .. } => true, // print, str, len ... keep nothing
                Inst::Call { func, args, .. } => args
                    .iter()
                    .enumerate()
                    .all(|(k, a)| *a != x || lent[*func as usize][k]),
                _ => false, // copied, stored, moved, appended ...
            };
            if !ok {
                return true;
            }
        }
    }
    false
}

/// Can a value of `ty` refer (through any number of steps) to a struct or list whose type can
/// reach itself, so that it may be part of a reference cycle? (The C backend tracks exactly these
/// objects for the cycle collector; this is the same question asked on types.)
pub fn may_cycle(ty: &Type, program: &Program) -> bool {
    let reach = |from: &Type| -> Vec<Type> {
        let mut seen: Vec<Type> = Vec::new();
        let mut work = contents(from, program);
        while let Some(t) = work.pop() {
            if !seen.contains(&t) {
                work.extend(contents(&t, program));
                seen.push(t);
            }
        }
        seen
    };
    let from_ty = {
        let mut r = reach(ty);
        r.push(ty.clone());
        r
    };
    from_ty
        .iter()
        .filter(|t| {
            matches!(
                t,
                Type::Struct(_) | Type::List(_) | Type::Dict(..) | Type::Set(_)
            )
        })
        .any(|t| reach(t).contains(t))
}

/// The types of the values held directly by a value of type `ty`.
fn contents(ty: &Type, program: &Program) -> Vec<Type> {
    match ty {
        Type::Struct(name) => program
            .structs
            .iter()
            .find(|s| &s.name == name)
            .map(|s| s.fields.iter().map(|(_, t)| t.clone()).collect())
            .unwrap_or_default(),
        Type::List(e) | Type::Option(e) | Type::Set(e) => vec![(**e).clone()],
        Type::Dict(k, v) => vec![(**k).clone(), (**v).clone()],
        Type::Result(a, b) => vec![(**a).clone(), (**b).clone()],
        Type::Enum(name) => program
            .enums
            .iter()
            .find(|e| &e.name == name)
            .map(|e| e.variants.iter().flat_map(|(_, p)| p.clone()).collect())
            .unwrap_or_default(),
        _ => vec![],
    }
}

// ---- after counting ----

/// Uses that matter for liveness: `drop` and `forget` only end a value.
fn real_uses(inst: &Inst) -> Vec<LocalId> {
    match inst {
        Inst::Drop { .. } | Inst::Forget { .. } => vec![],
        _ => uses(inst),
    }
}

/// The locals live at the end of each block (read later before being assigned again).
fn live_out(f: &Func) -> Vec<Vec<bool>> {
    let n = f.locals.len();
    let mut live_in = vec![vec![false; n]; f.blocks.len()];
    let mut out = vec![vec![false; n]; f.blocks.len()];
    loop {
        let mut changed = false;
        for bi in (0..f.blocks.len()).rev() {
            let b = &f.blocks[bi];
            let mut cur = vec![false; n];
            for s in successors(&b.term) {
                for (c, l) in cur.iter_mut().zip(&live_in[s as usize]) {
                    *c |= *l;
                }
            }
            if cur != out[bi] {
                out[bi] = cur.clone();
                changed = true;
            }
            for u in term_uses(&b.term) {
                cur[u as usize] = true;
            }
            for inst in b.insts.iter().rev() {
                if let Some(d) = def(inst) {
                    cur[d as usize] = false;
                }
                for u in real_uses(inst) {
                    cur[u as usize] = true;
                }
            }
            if cur != live_in[bi] {
                live_in[bi] = cur;
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

/// Is `x` read after instruction `i` of block `b` (before it is assigned again)?
fn live_after(f: &Func, live_out: &[Vec<bool>], b: usize, i: usize, x: LocalId) -> bool {
    let block = &f.blocks[b];
    for inst in &block.insts[i + 1..] {
        if real_uses(inst).contains(&x) {
            return true;
        }
        if def(inst) == Some(x) {
            return false;
        }
    }
    term_uses(&block.term).contains(&x) || live_out[b][x as usize]
}

/// The values an instruction stores into a container (a reference of their own goes there).
fn stored(inst: &Inst) -> Vec<LocalId> {
    match inst {
        Inst::NewStruct { fields, .. } => fields.clone(),
        Inst::NewList { elems, .. } => elems.clone(),
        Inst::NewEnum { payload, .. } => payload.clone(),
        Inst::SetField { value, .. }
        | Inst::ListSet { value, .. }
        | Inst::ListAppend { value, .. }
        | Inst::StoreGlobal { src: value, .. } => vec![*value],
        Inst::ListMethod { method, args, .. } if method == "insert" => vec![args[1]],
        Inst::MapSet { key, value, .. } => vec![*key, *value],
        Inst::MapMethod { method, args, .. } if method == "add" => vec![args[0]],
        _ => vec![],
    }
}

/// Does `inst` take over or keep a reference held by `x` (so `x` must own one)?
fn consumes(inst: &Inst, x: LocalId) -> bool {
    match inst {
        Inst::Copy { src, .. } | Inst::Move { src, .. } | Inst::Dup { src } => *src == x,
        Inst::StrAppend { dst, .. } | Inst::TensorUpdate { dst, .. } => *dst == x, // `rhs` is copied
        _ => stored(inst).contains(&x),
    }
}

/// Can `inst` free an object that some other local only borrows? (It drops a reference, or it runs
/// code that might.)
fn may_free(inst: &Inst, f: &Func, heap: &[bool], quiet: &[bool], python: &Calls) -> bool {
    match inst {
        _ if python.by(inst, f) => true,
        // Borrowed values live in containers, and strings and tensors are not containers.
        Inst::StrAppend { .. } | Inst::TensorUpdate { .. } => false,
        Inst::Drop { src } => !matches!(f.ty(*src), Type::Prim(Prim::Str) | Type::Tensor { .. }),
        Inst::Call { func, .. } => !quiet[*func as usize],
        // A number that is overwritten frees nothing.
        Inst::SetField { value, .. } | Inst::ListSet { value, .. } => heap[*value as usize],
        Inst::ListMethod { .. }
        | Inst::MapSet { .. }
        | Inst::MapMethod { .. }
        | Inst::StoreGlobal { .. } => true,
        _ => false,
    }
}

/// Forward "may hold a value" analysis; a `drop` of a local that is surely empty is removed.
fn drop_empty(f: &mut Func) {
    let n = f.locals.len();
    let step = |cur: &mut Vec<bool>, inst: &Inst| match inst {
        Inst::Drop { src } | Inst::Forget { src } => cur[*src as usize] = false,
        // A string literal has no owner.
        Inst::Const { dst, .. } => cur[*dst as usize] = false,
        Inst::Move { dst, src } => {
            cur[*src as usize] = false;
            cur[*dst as usize] = true;
        }
        _ => {
            if let Some(d) = def(inst) {
                cur[d as usize] = true;
            }
        }
    };
    let mut entry = vec![false; n];
    for p in &f.params {
        entry[*p as usize] = true;
    }
    let mut ins: Vec<Option<Vec<bool>>> = vec![None; f.blocks.len()];
    ins[0] = Some(entry);
    let mut work = vec![0usize];
    while let Some(bi) = work.pop() {
        let mut cur = ins[bi].clone().expect("queued blocks have an input");
        for inst in &f.blocks[bi].insts {
            step(&mut cur, inst);
        }
        for s in successors(&f.blocks[bi].term) {
            let s = s as usize;
            let merged = match &ins[s] {
                None => cur.clone(),
                Some(old) => old.iter().zip(&cur).map(|(a, b)| *a || *b).collect(),
            };
            if ins[s].as_ref() != Some(&merged) {
                ins[s] = Some(merged);
                work.push(s);
            }
        }
    }
    for (bi, input) in ins.into_iter().enumerate() {
        let Some(mut cur) = input else { continue }; // unreachable block
        let old = std::mem::take(&mut f.blocks[bi].insts);
        for inst in old {
            if let Inst::Drop { src } = inst
                && !cur[src as usize]
            {
                continue;
            }
            step(&mut cur, &inst);
            f.blocks[bi].insts.push(inst);
        }
    }
}

/// A value read out of a container (`d = o.f`, `d = xs[i]`, a payload, a constant) and then only
/// looked at, in the same block, while no instruction can free anything, does not need its own
/// reference: the `dup` goes and `d` is forgotten after its last use.
fn borrowed_reads(f: &mut Func, heap: &[bool], quiet: &[bool], python: &Calls) {
    let live = live_out(f);
    for bi in 0..f.blocks.len() {
        let mut i = 0;
        while i + 1 < f.blocks[bi].insts.len() {
            if let Some((dup_at, last)) = borrowed_read_at(f, &live, heap, quiet, python, bi, i) {
                let insts = &mut f.blocks[bi].insts;
                let d = def(&insts[i]).expect("a read defines a local");
                insts.remove(dup_at);
                let last = last.map_or(i, |l| l - 1); // indices after the dup moved down by one
                insts.insert(last + 1, Inst::Forget { src: d });
            }
            i += 1;
        }
    }
}

/// A value read out of something that keeps it.
fn is_read(inst: &Inst) -> bool {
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

/// For a borrowing read at `i` followed by its `dup`: where that dup is, and the last use of the
/// value (None: no use), if the read can be borrowed.
fn borrowed_read_at(
    f: &Func,
    live: &[Vec<bool>],
    heap: &[bool],
    quiet: &[bool],
    python: &Calls,
    bi: usize,
    i: usize,
) -> Option<(usize, Option<usize>)> {
    let insts = &f.blocks[bi].insts;
    let reads = is_read(&insts[i]);
    let d = def(&insts[i])?;
    if !reads || !heap[d as usize] || f.params.contains(&d) {
        return None;
    }
    if insts.get(i + 1) != Some(&Inst::Dup { src: d }) {
        return None;
    }
    let mut last = None;
    let mut barrier = false; // something that may free a container has run since the read
    for (j, inst) in insts.iter().enumerate().skip(i + 2) {
        if *inst == (Inst::Drop { src: d }) {
            return Some((i + 1, last)); // the value ends here
        }
        if uses(inst).contains(&d) {
            // Constants stay where they are, whatever runs.
            let fixed = matches!(insts[i], Inst::LoadGlobal { .. });
            let lent = !matches!(inst, Inst::Call { func, .. } if !quiet[*func as usize])
                && (fixed || !python.by(inst, f));
            if barrier || consumes(inst, d) || !lent {
                return None;
            }
            last = Some(j);
        }
        if def(inst) == Some(d) {
            return None;
        }
        barrier |= may_free(inst, f, heap, quiet, python);
    }
    if term_uses(&f.blocks[bi].term).contains(&d) || live[bi][d as usize] {
        return None;
    }
    Some((i + 1, last))
}

/// `dup y` for a store or a copy where that is `y`'s last use: hand `y`'s own reference over instead
/// (no `dup`; `y` is forgotten right after).
fn transfers(f: &mut Func, heap: &[bool], borrowed: &[LocalId], cyclic: &[bool]) {
    let live = live_out(f);
    for bi in 0..f.blocks.len() {
        let mut i = 0;
        while i < f.blocks[bi].insts.len() {
            if let Inst::Dup { src: y } = f.blocks[bi].insts[i]
                && heap[y as usize]
                && !borrowed.contains(&y)
                && let Some(j) = consumer(f, bi, i, y)
                // Moving a reference into an existing container can close a cycle and hides the
                // drop that tells the collector to look: a value that may be on a cycle keeps its
                // own reference. Nothing refers to a new container yet, so it closes no cycle.
                && (!cyclic[y as usize]
                    || matches!(
                        f.blocks[bi].insts[j],
                        Inst::Copy { .. }
                            | Inst::NewStruct { .. }
                            | Inst::NewList { .. }
                            | Inst::NewEnum { .. }
                    ))
                && !live_after(f, &live, bi, j, y)
                // `y` owns one reference: hand it over once (a second `dup` stays).
                && !f.blocks[bi].insts[j + 1..]
                    .iter()
                    .take_while(|k| matches!(k, Inst::Forget { .. }))
                    .any(|k| *k == Inst::Forget { src: y })
            {
                let insts = &mut f.blocks[bi].insts;
                insts.remove(i);
                insts.insert(j, Inst::Forget { src: y }); // j - 1 is the consumer now
                continue; // the instruction now at `i` has not been looked at
            }
            i += 1;
        }
    }
}

/// Free every value where it dies. Layer 1 drops locals when they are overwritten and at `return`;
/// this adds a `drop` after a local's last use, and at the start of a block that no longer needs a
/// local some way in still held. Dropping an empty local does nothing, so `drop_empty` can then
/// remove the late ones.
fn early_drops(f: &mut Func, heap: &[bool], borrowed: &[LocalId]) {
    let live = live_out(f);
    // What a `with` has to close is needed until it is closed, also where the end of the block is never reached:
    // an error in a `while True:` closes it too, and no instruction says so.
    let is_with = |x: LocalId| f.locals[x as usize].name == scepter_ir::OPEN;
    let closes = |i: &Inst| matches!(i, Inst::Intrinsic { name, .. } if name == "__with_pop");
    let owned: Vec<LocalId> = (0..f.locals.len() as LocalId)
        .filter(|l| heap[*l as usize] && !borrowed.contains(l))
        .collect();
    let live_in = |b: usize, x: LocalId| {
        for inst in &f.blocks[b].insts {
            if real_uses(inst).contains(&x) {
                return true;
            }
            if def(inst) == Some(x) {
                return false;
            }
        }
        term_uses(&f.blocks[b].term).contains(&x) || live[b][x as usize]
    };
    let mut at_start: Vec<Vec<LocalId>> = vec![vec![]; f.blocks.len()];
    for (b, block) in f.blocks.iter().enumerate() {
        for s in successors(&block.term) {
            for x in &owned {
                if live[b][*x as usize]
                    && !is_with(*x)
                    && !live_in(s as usize, *x)
                    && !at_start[s as usize].contains(x)
                {
                    at_start[s as usize].push(*x);
                }
            }
        }
    }
    for (b, start) in at_start.into_iter().enumerate() {
        let insts = &f.blocks[b].insts;
        let mut drops: Vec<(usize, LocalId)> = start.into_iter().map(|x| (0, x)).collect();
        for x in &owned {
            if live[b][*x as usize] || term_uses(&f.blocks[b].term).contains(x) {
                continue;
            }
            let Some(last) = insts
                .iter()
                .rposition(|i| real_uses(i).contains(x) || def(i) == Some(*x))
            else {
                continue;
            };
            if matches!(insts[last], Inst::Move { src, .. } if src == *x) {
                continue;
            }
            if is_with(*x) {
                let opened = |i: &Inst| matches!(i, Inst::Call { args, .. } if args.len() == 3 && args[2] == *x);
                let from = insts[..=last].iter().rposition(opened).map_or(0, |i| i + 1);
                if !insts[from..=last].iter().any(closes) {
                    continue; // when it is opened again, or at the end of the function
                }
            }
            // Not while a value read out of a container is borrowed: from its read to its `forget`.
            // (Strings and tensors are not containers: dropping one never ends a borrow.)
            let contains = !matches!(f.ty(*x), Type::Prim(Prim::Str) | Type::Tensor { .. });
            // Nor between a read and the `dup` that makes its value independent of the container.
            let borrowed = |src: LocalId, at: usize| {
                let read = insts[..at].iter().rfind(|d| def(d) == Some(src));
                contains && read.is_some_and(is_read)
            };
            let mut at = last + 1;
            loop {
                while matches!(insts.get(at), Some(Inst::Dup { .. })) {
                    at += 1;
                }
                let next = insts.get(at..).and_then(|rest| {
                    rest.iter().position(
                        |i| matches!(i, Inst::Forget { src } if src == x || borrowed(*src, at)),
                    )
                });
                match next {
                    Some(end) if insts[at + end] == (Inst::Forget { src: *x }) => {
                        at = usize::MAX; // handed over
                        break;
                    }
                    Some(end) => at += end + 1,
                    None => break,
                }
            }
            if at != usize::MAX {
                drops.push((at, *x));
            }
        }
        drops.sort_by_key(|d| std::cmp::Reverse(d.0));
        for (at, x) in drops {
            f.blocks[b].insts.insert(at, Inst::Drop { src: x });
        }
    }
}

/// The instruction right after `dup y` (past other `dup`s and `drop`s) that stores or copies `y`,
/// when it uses `y` in no other way.
fn consumer(f: &Func, bi: usize, i: usize, y: LocalId) -> Option<usize> {
    let insts = &f.blocks[bi].insts;
    for (j, inst) in insts.iter().enumerate().skip(i + 1) {
        match inst {
            Inst::Dup { .. } => continue,
            Inst::Drop { src } if *src != y => continue,
            _ => {}
        }
        let all_uses = uses(inst).iter().filter(|u| **u == y).count();
        let ok = match inst {
            Inst::Copy { dst, src } => *src == y && *dst != y,
            _ => stored(inst).iter().filter(|u| **u == y).count() == all_uses && all_uses > 0,
        };
        // A builtin is never a consumer (`print` keeps nothing).
        return (ok
            && !matches!(
                inst,
                Inst::Builtin {
                    which: Builtin::Print,
                    ..
                }
            ))
        .then_some(j);
    }
    None
}
