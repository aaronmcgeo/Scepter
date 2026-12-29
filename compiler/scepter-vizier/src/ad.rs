//! `grad`: reverse-mode automatic differentiation, from SIR to SIR (docs/grad.md).
//!
//! For `grad(f)` this module writes a new function: the body of `f` with every call inlined (the way
//! forward), followed by the way back, which visits the blocks that ran in reverse order and replaces
//! each instruction by its derivative rule (`rules.rs`). Both are ordinary SIR, so everything after this
//! pass (fusion, buffer reuse, reference counting) works on them as on any code. Nothing is recorded
//! about operations at run time; what the way back needs is known here:
//!
//! - **values**: an operand that a rule needs is used directly when it never changes, copied when it is
//!   assigned again later, and pushed on a list (popped on the way back) when it is computed in a loop;
//! - **paths**: a block with several predecessors remembers which one it came from.
//!
//! Every float or tensor local that matters has an **adjoint**: the derivative of the result for it.
//! Structs and lists have a **shadow**: an object of the same type whose floats and tensors are the
//! adjoints of those in the original. An adjoint tensor that nothing was added to yet may be empty
//! (`none`); inside shadows it is a tensor of zeros that is one repeated item.

mod rules;

use std::collections::{HashMap, HashSet};

use scepter_ir::validate::{def, successors, term_uses, uses};
use scepter_ir::{
    Block, Builtin, Const, Func, FuncId, GradOf, Inst, Local, LocalId, Program, Runs, Term, erase,
};
use scepter_sema::{Dim, Prim, Type};
use scepter_syntax::ast::{BinOp, UnOp};
use scepter_syntax::diagnostics::Diagnostic;
use scepter_syntax::source::Span;

use crate::fuse::is_elementwise;
use crate::inline::{callees, in_loop, inline_call, recursive};
use crate::simplify::{clean_blocks, redirect};

const F64: Type = Type::Prim(Prim::F64);
const I64: Type = Type::Prim(Prim::I64);
const BOOL: Type = Type::Prim(Prim::Bool);

/// Write the body of every gradient function of the program.
pub fn differentiate(program: &mut Program) -> Result<(), Vec<Diagnostic>> {
    let mut todo: Vec<FuncId> = (0..program.funcs.len() as FuncId)
        .filter(|f| program.funcs[*f as usize].grad_of.is_some())
        .collect();
    // A gradient of a function that itself uses gradients comes after those.
    while !todo.is_empty() {
        let ready = todo.iter().position(|g| {
            let mut seen = vec![false; program.funcs.len()];
            let of = program.funcs[*g as usize].grad_of.as_ref();
            let mut work: Vec<FuncId> = of.map(|o| o.func).into_iter().collect();
            while let Some(f) = work.pop() {
                if todo.contains(&f) {
                    return false;
                }
                if !std::mem::replace(&mut seen[f as usize], true) {
                    work.extend(callees(&program.funcs[f as usize]));
                }
            }
            true
        });
        let g = todo.remove(ready.unwrap_or(0));
        one(program, g).map_err(|d| vec![*d])?;
    }
    Ok(())
}

type Res<T> = Result<T, Box<Diagnostic>>;

fn no_derivative<T>(what: &str, span: Span, help: &str) -> Res<T> {
    let title = format!("{what} has no derivative");
    let label = "this is part of a function given to `grad`";
    Err(Box::new(Diagnostic::new("E0421", title, span, label, help)))
}

/// `x.field[i] = v` takes the tensor out of the field while it changes, so that it need not be copied (`set_item` in
/// scepter-ir). The way back needs what was there before, so here it stays.
fn keep_items(f: &mut Func) {
    let taken: HashSet<LocalId> = (f.blocks.iter().flat_map(|b| &b.insts))
        .filter_map(|i| match i {
            Inst::Tensor {
                dst, op: "taken", ..
            } => *dst,
            _ => None,
        })
        .collect();
    for b in &mut f.blocks {
        b.insts.retain(|i| match i {
            Inst::Tensor { dst: Some(l), .. }
            | Inst::SetField { value: l, .. }
            | Inst::ListSet { value: l, .. } => !taken.contains(l),
            _ => true,
        });
    }
}

fn one(program: &mut Program, g: FuncId) -> Res<()> {
    let target = program.funcs[g as usize].clone();
    let Some(of) = target.grad_of.clone() else {
        return Ok(());
    };
    let recursive = recursive(program);
    let mut f = program.funcs[of.func as usize].clone();
    // Inline every call that can be.
    loop {
        let can = |i: &Inst| matches!(i, Inst::Call { func, .. } if !recursive[*func as usize]);
        let site = f.blocks.iter().enumerate().find_map(|(b, block)| {
            let i = block.insts.iter().position(can)?;
            Some((b, i))
        });
        let Some((b, i)) = site else { break };
        let Inst::Call { func, .. } = f.blocks[b].insts[i] else {
            break;
        };
        inline_call(&mut f, b, i, &program.funcs[func as usize]);
    }
    keep_items(&mut f);
    clean_blocks(&mut f);
    crate::fuse::refine_shapes(&mut f);
    // The start is not part of a loop, so that it is a place for what happens once.
    if f.blocks.iter().any(|b| successors(&b.term).contains(&0)) {
        let entry = f.blocks[0].clone();
        f.blocks.push(entry);
        let moved = f.blocks.len() as u32 - 1;
        for b in &mut f.blocks {
            redirect(&mut b.term, 0, moved);
        }
        f.blocks[0] = Block {
            insts: vec![],
            term: Term::Jump(moved),
            origin: None,
        };
    }
    f.name = target.name;
    f.ret = target.ret;
    f.grad_of = Some(of.clone());
    f.span = target.span;
    let mut ad = Ad::new(program, f, &of);
    ad.find_active();
    ad.check_supported()?;
    ad.forward_shadows()?;
    ad.way_back()?;
    let mut f = ad.finish(&of);
    clean_blocks(&mut f);
    remove_dead(&mut f);
    crate::fuse::refine_shapes(&mut f);
    program.funcs[g as usize] = f;
    Ok(())
}

/// Do values of this type hold floats that could have a gradient (even where none is supported)?
fn has_floats(ty: &Type, p: &Program, seen: &mut Vec<String>) -> bool {
    match ty {
        Type::Prim(q) => q.is_float(),
        Type::Vec(..) => true,
        Type::Tensor { dtype, .. } => dtype.is_float(),
        Type::List(e) | Type::Option(e) | Type::Set(e) => has_floats(e, p, seen),
        Type::Dict(a, b) | Type::Result(a, b) => has_floats(a, p, seen) || has_floats(b, p, seen),
        Type::Struct(n) | Type::Enum(n) => {
            if seen.contains(n) {
                return false;
            }
            seen.push(n.clone());
            let of_structs = p.structs.iter().filter(|s| &s.name == n);
            let of_enums = p.enums.iter().filter(|e| &e.name == n);
            let mut inside: Vec<&Type> = of_structs
                .flat_map(|s| s.fields.iter().map(|f| &f.1))
                .collect();
            inside.extend(of_enums.flat_map(|e| e.variants.iter().flat_map(|v| &v.1)));
            inside.into_iter().any(|t| has_floats(t, p, seen))
        }
        _ => false,
    }
}

/// Structs and lists: one object with several names, so they have a shadow, not an adjoint.
fn is_object(ty: &Type) -> bool {
    matches!(ty, Type::Struct(_) | Type::List(_))
}

fn is_value(ty: &Type) -> bool {
    match ty {
        Type::Prim(p) => p.is_float(),
        Type::Tensor { dtype, .. } => dtype.is_float(),
        _ => false,
    }
}

fn is_tensor(ty: &Type) -> bool {
    matches!(ty, Type::Tensor { .. })
}

/// Tensor operations whose result does not change smoothly with any operand (or not at all).
const FLAT: [&str; 41] = [
    "lt",
    "le",
    "gt",
    "ge",
    "eq",
    "ne",
    "floor",
    "argmax",
    "top",
    "zeros_like",
    "ones_like",
    "detach",
    "size",
    "ndim",
    "numel",
    "check",
    "none",
    "zeros",
    "ones",
    "full",
    "rand",
    "randn",
    "arange",
    "device",
    "step_begin",
    "step_end",
    "device_of",
    "memory",
    "rand_like",
    "save_tensors",
    "load_tensors",
    "map",
    "view",
    "touch",
    "int_at",
    "float_at",
    "text_at",
    "format",
    "unpack",
    "turned",
    "neurons",
];

fn is_flat(op: &str) -> bool {
    matches!(
        op,
        "zeros_like" | "ones_like" | "size" | "ndim" | "numel" | "check" | "rand_like"
    )
}

/// From where to where derivatives flow in an instruction.
fn flows(inst: &Inst, f: &Func) -> Vec<(LocalId, LocalId)> {
    let to = |d: LocalId, from: &[LocalId]| from.iter().map(|s| (*s, d)).collect::<Vec<_>>();
    match inst {
        Inst::Copy { dst, src }
        | Inst::Unary {
            dst,
            op: UnOp::Neg,
            src,
            ..
        }
        | Inst::Convert { dst, src, .. }
        | Inst::ListCopy { dst, list: src }
        | Inst::GetField { dst, obj: src, .. }
        | Inst::ListGet { dst, list: src, .. }
        | Inst::ListGetUnchecked { dst, list: src, .. }
        | Inst::MapGet { dst, map: src, .. }
        | Inst::EnumPayload { dst, src, .. } => vec![(*src, *dst)],
        Inst::Binary {
            dst,
            op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow | BinOp::Mod,
            lhs,
            rhs,
            ..
        } => to(*dst, &[*lhs, *rhs]),
        Inst::Builtin {
            dst: Some(d),
            which: Builtin::Abs | Builtin::Min | Builtin::Max | Builtin::Sqrt,
            args,
            ..
        }
        | Inst::Intrinsic { dst: d, args, .. }
        | Inst::Vec {
            dst: Some(d), args, ..
        }
        | Inst::Call {
            dst: Some(d), args, ..
        }
        | Inst::NewStruct {
            dst: d,
            fields: args,
            ..
        }
        | Inst::NewList {
            dst: d,
            elems: args,
        }
        | Inst::NewEnum {
            dst: d,
            payload: args,
            ..
        }
        | Inst::TensorUpdate { dst: d, args, .. } => to(*d, args),
        Inst::Vec { args, .. } => to(args[0], &args[2..]),
        Inst::SetField { obj, value, .. }
        | Inst::ListAppend { list: obj, value }
        | Inst::ListSet {
            list: obj, value, ..
        }
        | Inst::ListSetUnchecked {
            list: obj, value, ..
        }
        | Inst::MapSet {
            map: obj, value, ..
        } => vec![(*value, *obj)],
        Inst::ListMethod {
            dst, list, args, ..
        } => {
            let mut v = to(*list, args);
            if is_value(f.ty(*dst)) || is_object(f.ty(*dst)) {
                v.push((*list, *dst));
            }
            v
        }
        Inst::MapMethod { dst, map, args, .. } => {
            let mut v = to(*map, args);
            v.push((*map, *dst));
            v
        }
        Inst::Tensor {
            dst: Some(d),
            op,
            args,
            ..
        } if !FLAT.contains(op) => match *op {
            "where" => to(*d, &args[1..]),
            "sum_to" | "expand_as" | "reshape_as" | "or_zero" | "to_as" | "unslice"
            | "unselect" | "part" | "unpart" => to(*d, &args[..1]),
            _ => to(*d, args),
        },
        _ => vec![],
    }
}

/// The adjoint of a local at one point of a block of the way back.
#[derive(Clone, Copy)]
enum Adj {
    /// Nothing was added since it was last used.
    Zero,
    /// This temporary; `true`: it may be empty.
    Is(LocalId, bool),
    /// In its variable, perhaps empty.
    InVar,
}

/// A saved value: the local, its version within the block, and whether only its shape was saved.
type Key = (LocalId, u32, bool);

struct Ad<'p> {
    p: &'p mut Program,
    f: Func,
    /// The number of blocks of the way forward.
    n: usize,
    wrt: Vec<LocalId>,
    looped: Vec<bool>,
    /// How often each local of the way forward is assigned (a parameter counts once), and where.
    defs: Vec<u32>,
    def_at: Vec<Option<(usize, usize)>>,
    active: Vec<bool>,
    /// Locals of the way forward that live in one block only.
    local: Vec<bool>,
    /// Tensors that exist in memory whatever happens: something other than an elementwise operation
    /// reads them.
    stored: Vec<bool>,

    /// Instructions to add on the way forward: at the start of the function, at the start of each
    /// block, before instruction i of each block, and after it.
    init: Vec<Inst>,
    start: Vec<Vec<Inst>>,
    pre: Vec<Vec<Vec<Inst>>>,
    post: Vec<Vec<Vec<Inst>>>,
    shadow: HashMap<LocalId, LocalId>,

    /// The way back: what the current block fetches first, and all blocks.
    pops: Vec<Inst>,
    back: Vec<Block>,
    cur: usize,
    loc: Span,
    adj: HashMap<LocalId, Adj>,
    adj_var: HashMap<LocalId, LocalId>,
    saved: HashMap<Key, LocalId>,
    zero_fns: HashMap<Type, FuncId>,
    add_fns: HashMap<Type, FuncId>,
}

impl<'p> Ad<'p> {
    fn new(p: &'p mut Program, f: Func, of: &GradOf) -> Self {
        let mut defs = vec![0; f.locals.len()];
        let mut def_at = vec![None; f.locals.len()];
        let mut seen: Vec<Option<usize>> = vec![None; f.locals.len()];
        let mut local = vec![true; f.locals.len()];
        let mut stored = vec![false; f.locals.len()];
        for x in &f.params {
            defs[*x as usize] += 1;
            local[*x as usize] = false;
        }
        for (b, block) in f.blocks.iter().enumerate() {
            let mut see = |l: LocalId| {
                let s = &mut seen[l as usize];
                if s.is_some_and(|k| k != b) {
                    local[l as usize] = false;
                }
                *s = Some(b);
            };
            for (i, inst) in block.insts.iter().enumerate() {
                if !matches!(inst, Inst::Tensor { op, .. } if is_elementwise(op) || is_flat(op)) {
                    uses(inst)
                        .into_iter()
                        .for_each(|l| stored[l as usize] = true);
                }
                uses(inst).into_iter().for_each(&mut see);
                if let Some(d) = def(inst) {
                    see(d);
                    defs[d as usize] += 1;
                    def_at[d as usize] = Some((b, i));
                }
            }
            for l in term_uses(&block.term) {
                see(l);
                stored[l as usize] = true;
            }
        }
        let slots = |more: usize| -> Vec<Vec<Vec<Inst>>> {
            f.blocks
                .iter()
                .map(|b| vec![vec![]; b.insts.len() + more])
                .collect()
        };
        Ad {
            n: f.blocks.len(),
            wrt: of.wrt.iter().map(|k| f.params[*k]).collect(),
            looped: in_loop(&f.blocks),
            defs,
            def_at,
            active: vec![false; f.locals.len()],
            local,
            stored,
            init: vec![],
            start: vec![vec![]; f.blocks.len()],
            pre: slots(1),
            post: slots(0),
            shadow: HashMap::new(),
            pops: vec![],
            back: vec![],
            cur: 0,
            loc: f.span,
            adj: HashMap::new(),
            adj_var: HashMap::new(),
            saved: HashMap::new(),
            zero_fns: HashMap::new(),
            add_fns: HashMap::new(),
            f,
            p,
        }
    }

    fn ty(&self, l: LocalId) -> Type {
        self.f.locals[l as usize].ty.clone()
    }

    fn temp(&mut self, ty: Type) -> LocalId {
        self.f.locals.push(Local {
            name: String::new(),
            ty,
            is_temp: true,
        });
        self.f.locals.len() as LocalId - 1
    }

    /// A local that is assigned more than once.
    fn variable(&mut self, ty: Type) -> LocalId {
        let v = self.temp(ty);
        self.f.locals[v as usize].is_temp = false;
        v
    }

    // ---- what has a derivative ----

    /// A local is active when it depends on a parameter of `wrt` and the result depends on it. Objects
    /// can have several names: all objects of one type are active together.
    fn find_active(&mut self) {
        let f = &self.f;
        let floats: Vec<bool> = f
            .locals
            .iter()
            .map(|l| has_floats(&l.ty, self.p, &mut vec![]))
            .collect();
        let edges: Vec<(LocalId, LocalId)> = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .flat_map(|i| flows(i, f))
            .filter(|(a, b)| floats[*a as usize] && floats[*b as usize])
            .collect();
        let close = |start: Vec<LocalId>, back: bool| {
            let mut on = vec![false; f.locals.len()];
            let mut types: HashSet<&Type> = HashSet::new();
            for l in start {
                on[l as usize] = floats[l as usize];
            }
            loop {
                let mut changed = false;
                for (l, x) in on.iter_mut().enumerate() {
                    let t = &f.locals[l].ty;
                    if is_value(t) {
                        continue;
                    }
                    if *x {
                        changed |= types.insert(t);
                    } else if types.contains(t) {
                        *x = true;
                        changed = true;
                    }
                }
                for (a, b) in &edges {
                    let (from, to) = if back { (b, a) } else { (a, b) };
                    if on[*from as usize] && !on[*to as usize] {
                        on[*to as usize] = true;
                        changed = true;
                    }
                }
                if !changed {
                    return on;
                }
            }
        };
        let returned = |b: &Block| match b.term {
            Term::Return(v) => v,
            _ => None,
        };
        let results = f.blocks.iter().filter_map(returned).collect();
        let (varied, useful) = (close(self.wrt.clone(), false), close(results, true));
        self.active = varied.iter().zip(useful).map(|(a, b)| *a && b).collect();
    }

    fn is_active(&self, l: LocalId) -> bool {
        self.active.get(l as usize).copied().unwrap_or(false)
    }

    fn check_supported(&self) -> Res<()> {
        for inst in self.f.blocks.iter().flat_map(|b| &b.insts) {
            let hit = flows(inst, &self.f)
                .iter()
                .any(|(a, b)| self.is_active(*a) && self.is_active(*b));
            if !hit {
                continue;
            }
            let at = self.f.span;
            match inst {
                Inst::Call { loc, .. } => {
                    return no_derivative("a recursive function", *loc, "write it as a loop");
                }
                Inst::Vec { loc, .. } => {
                    return no_derivative("a `vec` operation", *loc, "use tensors");
                }
                Inst::NewEnum { .. } | Inst::EnumPayload { .. } => {
                    let help = "keep numbers that need a gradient in structs, lists and tensors";
                    return no_derivative("an enum, Option or Result", at, help);
                }
                Inst::MapGet { .. } | Inst::MapSet { .. } | Inst::MapMethod { .. } => {
                    return no_derivative("a dict or set", at, "use a list or a struct");
                }
                Inst::ListMethod {
                    method, loc, args, ..
                } if method != "pop" || !args.is_empty() => {
                    let what = format!("the list method `{method}`");
                    return no_derivative(&what, *loc, "`append` and `pop` have one");
                }
                Inst::Py { loc, .. } => {
                    let help = "use Python before, and give the function tensors";
                    return no_derivative("an object of Python", *loc, help);
                }
                Inst::Intrinsic { name, .. } if !rules::INTRINSICS.contains(&name.as_str()) => {
                    return no_derivative(&format!("`{}`", name.trim_start_matches('_')), at, "");
                }
                Inst::Tensor {
                    op: "tensor", loc, ..
                } => {
                    let help = "keep the values in a tensor from the start";
                    return no_derivative("a tensor made from a list", *loc, help);
                }
                Inst::Tensor {
                    op: "tolist", loc, ..
                } => {
                    let help = "use tensor operations, or .item()";
                    return no_derivative("`tolist`", *loc, help);
                }
                _ => {}
            }
        }
        Ok(())
    }

    // ---- shadows, on the way forward ----

    fn shadow_of(&mut self, l: LocalId) -> LocalId {
        if let Some(s) = self.shadow.get(&l) {
            return *s;
        }
        let s = self.variable(self.ty(l));
        self.shadow.insert(l, s);
        s
    }

    /// The shadow of a value that is being stored: its shadow object, zeros, or itself when it has no
    /// floats (an index in a shadow is a copy of the index).
    fn cell(&mut self, v: LocalId, out: &mut Vec<Inst>) -> LocalId {
        let ty = self.ty(v);
        if is_object(&ty) && self.is_active(v) {
            return self.shadow_of(v);
        }
        self.zeros(v, &ty, out)
    }

    fn zeros(&mut self, v: LocalId, ty: &Type, out: &mut Vec<Inst>) -> LocalId {
        match ty {
            Type::Prim(p) if p.is_float() => {
                let dst = self.temp(ty.clone());
                out.push(float(dst, 0.0));
                dst
            }
            Type::Tensor { dtype, .. } if dtype.is_float() => {
                let dst = self.temp(ty.clone());
                out.push(tensor(dst, "zeros_like", vec![v], vec![], self.loc));
                dst
            }
            t if is_object(t) && has_floats(t, self.p, &mut vec![]) => {
                let func = self.zero_fn(t);
                let dst = self.temp(ty.clone());
                out.push(Inst::Call {
                    dst: Some(dst),
                    func,
                    args: vec![v],
                    loc: self.loc,
                });
                dst
            }
            _ => v,
        }
    }

    /// Give every active object its shadow, wherever the way forward makes or finds one.
    fn forward_shadows(&mut self) -> Res<()> {
        for x in self.f.params.clone() {
            if is_object(&self.ty(x)) && (self.is_active(x) || self.wrt.contains(&x)) {
                let (s, ty) = (self.shadow_of(x), self.ty(x));
                let mut out = vec![];
                let z = self.zeros(x, &ty, &mut out);
                out.push(Inst::Copy { dst: s, src: z });
                self.init.extend(out);
            }
        }
        for b in 0..self.n {
            for i in 0..self.f.blocks[b].insts.len() {
                let inst = self.f.blocks[b].insts[i].clone();
                self.post[b][i] = self.forward_shadow(&inst)?;
            }
        }
        Ok(())
    }

    fn forward_shadow(&mut self, inst: &Inst) -> Res<Vec<Inst>> {
        let mut out = vec![];
        let dst = def(inst).filter(|d| self.is_active(*d) && is_object(&self.ty(*d)));
        match (inst, dst) {
            (Inst::Copy { src, .. }, Some(d)) => {
                let (dst, src) = (self.shadow_of(d), self.shadow_of(*src));
                out.push(Inst::Copy { dst, src });
            }
            (Inst::ListCopy { list, .. }, Some(d)) => {
                let (dst, list) = (self.shadow_of(d), self.shadow_of(*list));
                out.push(Inst::ListCopy { dst, list });
            }
            (Inst::GetField { obj, field, .. }, Some(d)) => {
                let (dst, obj, field) = (self.shadow_of(d), self.shadow_of(*obj), *field);
                out.push(Inst::GetField { dst, obj, field });
            }
            (
                Inst::ListGet { list, index, .. } | Inst::ListGetUnchecked { list, index, .. },
                Some(d),
            ) => {
                let (dst, list) = (self.shadow_of(d), self.shadow_of(*list));
                out.push(item(dst, list, *index));
            }
            (Inst::NewStruct { fields, .. }, Some(d)) => {
                let fields = fields.iter().map(|v| self.cell(*v, &mut out)).collect();
                let dst = self.shadow_of(d);
                out.push(Inst::NewStruct {
                    dst,
                    fields,
                    on_stack: false,
                });
            }
            (Inst::NewList { elems, .. }, Some(d)) => {
                let elems = elems.iter().map(|v| self.cell(*v, &mut out)).collect();
                let dst = self.shadow_of(d);
                out.push(Inst::NewList { dst, elems });
            }
            (Inst::ListMethod { dst, list, loc, .. }, _)
                if self.is_active(*list) && !self.ty(*dst).is_none() =>
            {
                let ty = self.ty(*dst);
                let to = if is_object(&ty) && self.is_active(*dst) {
                    self.shadow_of(*dst)
                } else {
                    self.temp(ty)
                };
                let list = self.shadow_of(*list);
                out.push(pop(to, list, *loc));
            }
            (Inst::ListAppend { list, value }, _) if self.is_active(*list) => {
                let value = self.cell(*value, &mut out);
                let list = self.shadow_of(*list);
                out.push(Inst::ListAppend { list, value });
            }
            (Inst::SetField { obj, field, value }, _) if self.is_active(*obj) => {
                let value = self.cell(*value, &mut out);
                let (obj, field) = (self.shadow_of(*obj), *field);
                out.push(Inst::SetField { obj, field, value });
            }
            (
                Inst::ListSet {
                    list,
                    index,
                    value,
                    loc,
                },
                _,
            ) if self.is_active(*list) => {
                let value = self.cell(*value, &mut out);
                let (list, index, loc) = (self.shadow_of(*list), *index, *loc);
                out.push(Inst::ListSet {
                    list,
                    index,
                    value,
                    loc,
                });
            }
            (Inst::LoadGlobal { dst: g, .. }, Some(d)) => {
                let ty = self.ty(d);
                let src = self.zeros(*g, &ty, &mut out);
                let dst = self.shadow_of(d);
                out.push(Inst::Copy { dst, src });
            }
            (_, Some(_)) => {
                return no_derivative("this use of a list or struct", self.f.span, "");
            }
            _ => {}
        }
        Ok(out)
    }

    // ---- values of the way forward, on the way back ----

    /// How often `x` was assigned in block `b` before instruction `i`.
    fn version(&self, x: LocalId, b: usize, i: usize) -> u32 {
        let before = &self.f.blocks[b].insts[..i];
        before.iter().filter(|k| def(k) == Some(x)).count() as u32
    }

    /// Does `x` keep one value for the whole call?
    fn is_fixed(&self, x: LocalId) -> bool {
        self.defs[x as usize] == 1 && self.def_at[x as usize].is_none_or(|(b, _)| !self.looped[b])
    }

    /// The instruction that assigns `x`, if there is only one.
    fn only_def(&self, x: LocalId) -> Option<&Inst> {
        let (b, i) = self.def_at[x as usize]?;
        (self.defs[x as usize] == 1).then(|| &self.f.blocks[b].insts[i])
    }

    /// The value that `x` had before instruction `i` of block `b`, for the way back through `b`.
    fn save(&mut self, x: LocalId, b: usize, i: usize) -> LocalId {
        // A constant is written again, and so is a tensor made from a constant.
        match self.only_def(x).cloned() {
            Some(Inst::Const { value, .. }) => {
                let dst = self.temp(self.ty(x));
                self.emit(Inst::Const { dst, value });
                return dst;
            }
            Some(Inst::Tensor {
                op: "scalar",
                args,
                ints,
                loc,
                ..
            }) if matches!(self.only_def(args[0]), Some(Inst::Const { .. })) => {
                let number = self.save(args[0], b, i);
                let dst = self.temp(self.ty(x));
                self.emit(tensor(dst, "scalar", vec![number], ints, loc));
                return dst;
            }
            _ => {}
        }
        let key = (x, self.version(x, b, i), false);
        self.keep(x, key, self.is_fixed(x), b, i)
    }

    /// `save` for an operand of an elementwise operation: what such operations made is computed again
    /// from their one operand that is in memory, instead of being kept. It costs a little arithmetic in
    /// a kernel that runs anyway, and saves writing, keeping and reading a tensor.
    fn save_light(&mut self, x: LocalId, b: usize, i: usize) -> LocalId {
        let key = (x, self.version(x, b, i), false);
        if self.stored[x as usize] || self.saved.contains_key(&key) {
            return self.save(x, b, i);
        }
        let mut leaves = vec![];
        if !self.leaves(x, b, 0, &mut leaves) || leaves.len() > 1 {
            return self.save(x, b, i);
        }
        self.again(x, b)
    }

    /// The tensors that `x` is computed from by elementwise operations of block `b`. False: too many, or
    /// `x` is not made that way.
    fn leaves(&self, x: LocalId, b: usize, depth: usize, out: &mut Vec<LocalId>) -> bool {
        let Some(Inst::Tensor { op, args, .. }) = self.only_def(x) else {
            return false;
        };
        let here = self.def_at[x as usize].is_some_and(|(d, _)| d == b);
        if !here || !is_elementwise(op) || depth == 8 {
            return false;
        }
        args.iter().all(|a| {
            if matches!(self.only_def(*a), Some(Inst::Tensor { op: "scalar", .. })) {
                return true;
            }
            if self.stored[*a as usize] || !self.leaves(*a, b, depth + 1, &mut vec![]) {
                if !out.contains(a) {
                    out.push(*a);
                }
                return out.len() <= 1;
            }
            self.leaves(*a, b, depth + 1, out)
        })
    }

    /// Compute `x`, made in block `b`, again on the way back.
    fn again(&mut self, x: LocalId, b: usize) -> LocalId {
        let Some(k) = self.def_at[x as usize].map(|(_, k)| k) else {
            return x;
        };
        let Some(Inst::Tensor {
            op,
            args,
            ints,
            loc,
            ..
        }) = self.only_def(x).cloned()
        else {
            return x;
        };
        let mut vals = Vec::new();
        for a in args {
            let inner = !self.stored[a as usize] && self.leaves(a, b, 1, &mut vec![]);
            vals.push(if inner {
                self.again(a, b)
            } else {
                self.save(a, b, k)
            });
        }
        let dst = self.temp(self.ty(x));
        self.emit(tensor(dst, op, vals, ints, loc));
        dst
    }

    /// Like `save`, for the shadow of `x`.
    fn save_shadow(&mut self, x: LocalId, b: usize, i: usize) -> LocalId {
        let s = self.shadow_of(x);
        let key = (s, self.version(x, b, i), false);
        self.keep(s, key, self.is_fixed(x), b, i)
    }

    fn keep(&mut self, x: LocalId, key: Key, fixed: bool, b: usize, i: usize) -> LocalId {
        if fixed {
            return x;
        }
        if let Some(t) = self.saved.get(&key) {
            return *t;
        }
        let ty = self.ty(x);
        let t = self.temp(ty.clone());
        if self.looped[b] {
            let list = self.stack(&ty);
            self.pre[b][i].push(Inst::ListAppend { list, value: x });
            self.pops.push(pop(t, list, self.loc));
        } else {
            self.pre[b][i].push(Inst::Copy { dst: t, src: x });
        }
        self.saved.insert(key, t);
        t
    }

    /// A list that lives as long as the call.
    fn stack(&mut self, ty: &Type) -> LocalId {
        let list = self.variable(Type::list(erase(ty)));
        self.init.push(Inst::NewList {
            dst: list,
            elems: vec![],
        });
        list
    }

    /// A tensor of the shape that `x` had before instruction `i`: zeros, which take no space.
    fn shape(&mut self, x: LocalId, b: usize, i: usize) -> LocalId {
        let v = self.version(x, b, i);
        if self.f.params.contains(&x) && self.is_fixed(x) {
            return x; // the caller keeps it anyway
        }
        for key in [(x, v, false), (x, v, true)] {
            if let Some(t) = self.saved.get(&key) {
                return *t;
            }
        }
        let z = self.temp(self.ty(x));
        self.pre[b][i].push(tensor(z, "zeros_like", vec![x], vec![], self.loc));
        let t = self.keep(z, (x, v, true), !self.looped[b], b, i);
        self.saved.insert((x, v, true), t);
        t
    }

    // ---- adjoints ----

    fn emit(&mut self, inst: Inst) {
        self.back[self.cur].insts.push(inst);
    }

    /// The variable that holds the adjoint of `l` between blocks.
    fn adjoint_var(&mut self, l: LocalId) -> LocalId {
        if let Some(v) = self.adj_var.get(&l) {
            return *v;
        }
        let v = self.variable(erase(&self.ty(l)));
        let reset = self.empty(v);
        self.init.push(reset);
        self.adj_var.insert(l, v);
        v
    }

    fn empty(&self, v: LocalId) -> Inst {
        if is_tensor(&self.ty(v)) {
            tensor(v, "none", vec![], vec![], self.loc)
        } else {
            float(v, 0.0)
        }
    }

    fn state(&self, l: LocalId) -> Adj {
        let unknown = if self.local[l as usize] {
            Adj::Zero
        } else {
            Adj::InVar
        };
        self.adj.get(&l).copied().unwrap_or(unknown)
    }

    /// The adjoint of `l`, which is zero from here on (backwards, `l` has not been assigned yet).
    /// The bool: it may be empty.
    fn take(&mut self, l: LocalId) -> Option<(LocalId, bool)> {
        if !self.is_active(l) {
            return None;
        }
        let state = self.state(l);
        self.adj.insert(l, Adj::Zero);
        match state {
            Adj::Zero => None,
            Adj::Is(t, maybe) => Some((t, maybe)),
            Adj::InVar => {
                let v = self.adjoint_var(l);
                let ty = self.ty(l);
                let t = self.temp(ty.clone());
                self.emit(Inst::Copy { dst: t, src: v });
                let reset = self.empty(v);
                self.emit(reset);
                Some((t, is_tensor(&ty)))
            }
        }
    }

    /// Like `take`, never empty. `i`: the instruction that assigned `l`.
    fn take_full(&mut self, l: LocalId, b: usize, i: usize) -> Option<LocalId> {
        let (t, maybe) = self.take(l)?;
        if !maybe {
            return Some(t);
        }
        let like = self.shape(l, b, i + 1);
        let ty = self.ty(l);
        Some(self.op("or_zero", &ty, vec![t, like], vec![]))
    }

    /// Add `t` to the adjoint of `l`.
    fn add(&mut self, l: LocalId, t: LocalId, maybe: bool) {
        if !self.is_active(l) {
            return;
        }
        let ty = self.ty(l);
        match self.state(l) {
            Adj::Zero => {
                self.adj.insert(l, Adj::Is(t, maybe));
            }
            Adj::Is(old, empty) => {
                let op = if maybe || empty { "plus" } else { "add" };
                let sum = self.binary(op, &ty, old, t);
                self.adj.insert(l, Adj::Is(sum, maybe && empty));
            }
            Adj::InVar => {
                let v = self.adjoint_var(l);
                if is_tensor(&ty) {
                    self.emit(Inst::TensorUpdate {
                        dst: v,
                        op: "accumulate",
                        args: vec![t],
                        axis: 0,
                        loc: self.loc,
                    });
                } else {
                    let sum = self.binary("add", &ty, v, t);
                    self.emit(Inst::Copy { dst: v, src: sum });
                }
            }
        }
    }

    /// Write the adjoints that other blocks need into their variables.
    fn flush(&mut self) {
        let mut known: Vec<(LocalId, Adj)> = self.adj.drain().collect();
        known.sort_by_key(|k| k.0);
        for (l, a) in known {
            if let Adj::Is(t, _) = a
                && !self.local[l as usize]
            {
                let v = self.adjoint_var(l);
                self.emit(Inst::Copy { dst: v, src: t });
            }
        }
    }

    // ---- the way back ----

    fn new_block(&mut self) -> usize {
        self.back.push(Block {
            insts: vec![],
            term: Term::Unreachable,
            origin: None,
        });
        self.back.len() - 1
    }

    fn way_back(&mut self) -> Res<()> {
        let mut preds: Vec<Vec<usize>> = vec![vec![]; self.n];
        for (b, block) in self.f.blocks.iter().enumerate() {
            for s in successors(&block.term) {
                if !preds[s as usize].contains(&b) {
                    preds[s as usize].push(b);
                }
            }
        }
        // One block per block, in the same order, then the end.
        for _ in 0..=self.n {
            self.new_block();
        }
        let from = self.variable(I64);
        for b in 0..self.n {
            self.cur = b;
            self.adj.clear();
            self.saved.clear();
            self.loc = self.f.span;
            let end = self.f.blocks[b].insts.len();
            if let Term::Return(Some(v)) = self.f.blocks[b].term
                && self.is_active(v)
            {
                let ty = self.ty(v);
                let known = matches!(&ty, Type::Tensor { dims, .. } if dims.is_empty());
                let one = if known {
                    self.constant(1.0, &ty)
                } else if is_tensor(&ty) {
                    let like = self.shape(v, b, end);
                    self.op("ones_like", &ty, vec![like], vec![])
                } else {
                    self.number(1.0, &ty)
                };
                self.adj.insert(v, Adj::Is(one, false));
            }
            for i in (0..end).rev() {
                let inst = self.f.blocks[b].insts[i].clone();
                self.reverse(&inst, b, i)?;
            }
            self.flush();
            // Back to where this block was entered from.
            let target = |p: usize| (self.n + p) as u32;
            let term = match preds[b].as_slice() {
                [] => Term::Jump(target(self.n)),
                [one] => Term::Jump(target(*one)),
                several => {
                    let cases = several.iter().map(|p| (*p as i64, target(*p))).collect();
                    let default = target(several[0]);
                    let value = self.temp(I64);
                    if self.looped[b] {
                        let list = self.stack(&I64);
                        self.start[b].push(Inst::ListAppend { list, value: from });
                        self.pops.push(pop(value, list, self.loc));
                    } else {
                        self.start[b].push(Inst::Copy {
                            dst: value,
                            src: from,
                        });
                    }
                    Term::Switch {
                        value,
                        cases,
                        default,
                    }
                }
            };
            self.back[self.cur].term = term;
            let pops = std::mem::take(&mut self.pops);
            self.back[b].insts.splice(0..0, pops);
            self.pre[b][end].push(int(from, b as i128));
        }
        self.init.push(int(from, 0));
        Ok(())
    }

    // ---- helper functions ----

    /// `fn(x: T) -> T`: an object of the same form with zeros for its floats and float tensors.
    fn zero_fn(&mut self, ty: &Type) -> FuncId {
        if let Some(f) = self.zero_fns.get(ty) {
            return *f;
        }
        let name = format!("__zeros.{ty}").replace(['[', ']', ',', ' ', '*', '?'], "_");
        let known = self.p.funcs.iter().position(|f| f.name == name);
        let id = known.unwrap_or(self.p.funcs.len()) as FuncId;
        self.zero_fns.insert(ty.clone(), id);
        if known.is_some() {
            return id;
        }
        self.p.funcs.push(helper(name, 1, ty.clone(), self.f.span));
        // `zeros` makes locals in the function being built: lend it this one.
        let outer = std::mem::take(&mut self.f.locals);
        let x = self.temp(ty.clone());
        let result = self.variable(ty.clone());
        let blocks = if let Type::List(e) = ty {
            let counter = Counter::new(self);
            let v = self.temp((**e).clone());
            let mut body = vec![item(v, x, counter.k)];
            let value = self.zeros(v, e, &mut body);
            body.push(Inst::ListAppend {
                list: result,
                value,
            });
            let first = Inst::NewList {
                dst: result,
                elems: vec![],
            };
            counter.walk(vec![first], x, body, Term::Return(Some(result)))
        } else {
            let def = |s: &&scepter_ir::StructDef| Type::Struct(s.name.clone()) == *ty;
            let types: Vec<Type> = self
                .p
                .structs
                .iter()
                .find(def)
                .map_or(vec![], |s| s.fields.iter().map(|f| f.1.clone()).collect());
            let (mut insts, mut fields) = (vec![], vec![]);
            for (field, t) in types.iter().enumerate() {
                let dst = self.temp(t.clone());
                insts.push(Inst::GetField { dst, obj: x, field });
                fields.push(self.zeros(dst, t, &mut insts));
            }
            insts.push(Inst::NewStruct {
                dst: result,
                fields,
                on_stack: false,
            });
            vec![Block {
                insts,
                term: Term::Return(Some(result)),
                origin: None,
            }]
        };
        let locals = std::mem::replace(&mut self.f.locals, outer);
        let f = &mut self.p.funcs[id as usize];
        (f.locals, f.blocks) = (locals, blocks);
        id
    }

    /// `fn(to: list[T], from: list[T])`: add the items of `from` to those of `to`.
    fn add_fn(&mut self, ty: &Type) -> FuncId {
        if let Some(f) = self.add_fns.get(ty) {
            return *f;
        }
        let Type::List(e) = ty else { return 0 };
        let outer = std::mem::take(&mut self.f.locals);
        let (to, from) = (self.temp(ty.clone()), self.temp(ty.clone()));
        let counter = Counter::new(self);
        let (x, y) = (self.temp((**e).clone()), self.temp((**e).clone()));
        let sum = self.temp((**e).clone());
        let add = if is_tensor(e) {
            tensor(sum, "plus", vec![x, y], vec![], self.loc)
        } else {
            Inst::Binary {
                dst: sum,
                op: BinOp::Add,
                lhs: x,
                rhs: y,
                loc: self.loc,
            }
        };
        let store = Inst::ListSet {
            list: to,
            index: counter.k,
            value: sum,
            loc: self.loc,
        };
        let body = vec![item(x, to, counter.k), item(y, from, counter.k), add, store];
        let id = self.p.funcs.len() as FuncId;
        let none = Type::Prim(Prim::None);
        let mut f = helper(format!("__add{id}"), 2, none, self.f.span);
        f.blocks = counter.walk(vec![], to, body, Term::Return(None));
        f.locals = std::mem::replace(&mut self.f.locals, outer);
        self.p.funcs.push(f);
        self.add_fns.insert(ty.clone(), id);
        id
    }

    // ---- putting it together ----

    fn finish(mut self, of: &GradOf) -> Func {
        // The end of the way back: the gradients of the parameters.
        self.cur = self.n;
        let mut grads = Vec::new();
        for x in self.wrt.clone() {
            let ty = erase(&self.ty(x));
            grads.push(if is_object(&ty) {
                self.shadow_of(x)
            } else if !self.is_active(x) {
                let mut out = vec![];
                let z = self.zeros(x, &ty, &mut out);
                self.back[self.cur].insts.extend(out);
                z
            } else {
                let v = self.adjoint_var(x);
                if is_tensor(&ty) {
                    self.op("or_zero", &ty, vec![v, x], vec![])
                } else {
                    v
                }
            });
        }
        let returned = self.f.blocks.iter().find_map(|b| match b.term {
            Term::Return(v) => v,
            _ => None,
        });
        let value = self.variable(returned.map_or(F64, |v| erase(&self.ty(v))));
        let result = if of.record {
            let dst = self.temp(self.f.ret.clone());
            let mut fields = vec![value, grads[0]];
            fields.extend(&grads);
            self.emit(Inst::NewStruct {
                dst,
                fields,
                on_stack: false,
            });
            dst
        } else {
            grads[0]
        };
        self.back[self.n].term = Term::Return(Some(result));

        // The way forward, with what was added to it.
        let n = self.n as u32;
        let mut blocks = Vec::new();
        for (b, block) in std::mem::take(&mut self.f.blocks).into_iter().enumerate() {
            let mut insts = if b == 0 {
                std::mem::take(&mut self.init)
            } else {
                vec![]
            };
            insts.append(&mut self.start[b]);
            for (i, inst) in block.insts.into_iter().enumerate() {
                insts.append(&mut self.pre[b][i]);
                insts.push(inst);
                insts.append(&mut self.post[b][i]);
            }
            if let Some(last) = self.pre[b].last_mut() {
                insts.append(last);
            }
            let term = match block.term {
                Term::Return(Some(v)) => {
                    insts.push(Inst::Copy { dst: value, src: v });
                    Term::Jump(n + b as u32)
                }
                t => t,
            };
            blocks.push(Block {
                insts,
                term,
                origin: None,
            });
        }
        blocks.append(&mut self.back);
        self.f.blocks = blocks;
        self.f
    }
}

fn helper(name: String, params: LocalId, ret: Type, span: Span) -> Func {
    Func {
        name,
        params: (0..params).collect(),
        ret,
        locals: vec![],
        blocks: vec![],
        span,
        par_body: false,
        runs: Runs::Loop,
        fast_loops: vec![],
        grad_of: None,
    }
}

/// The locals of a loop over the positions of a list.
struct Counter {
    n: LocalId,
    k: LocalId,
    one: LocalId,
    go: LocalId,
}

impl Counter {
    fn new(ad: &mut Ad) -> Counter {
        Counter {
            n: ad.temp(I64),
            k: ad.variable(I64),
            one: ad.temp(I64),
            go: ad.temp(BOOL),
        }
    }

    /// `first; for k in 0..len(list): body; end`
    fn walk(&self, first: Vec<Inst>, list: LocalId, body: Vec<Inst>, end: Term) -> Vec<Block> {
        let Counter { n, k, one, go } = *self;
        let binary = |dst, op, rhs| Inst::Binary {
            dst,
            op,
            lhs: k,
            rhs,
            loc: Span::default(),
        };
        let mut start = first;
        start.push(Inst::Builtin {
            dst: Some(n),
            which: Builtin::Len,
            args: vec![list],
            loc: Span::default(),
        });
        start.extend([int(k, 0), int(one, 1)]);
        let mut body = body;
        body.push(binary(k, BinOp::Add, one));
        let block = |insts, term| Block {
            insts,
            term,
            origin: None,
        };
        let test = Term::Branch {
            cond: go,
            then_block: 2,
            else_block: 3,
        };
        vec![
            block(start, Term::Jump(1)),
            block(vec![binary(go, BinOp::Lt, n)], test),
            block(body, Term::Jump(1)),
            block(vec![], end),
        ]
    }
}

// ---- instructions ----

fn tensor(dst: LocalId, op: &'static str, args: Vec<LocalId>, ints: Vec<i64>, loc: Span) -> Inst {
    Inst::Tensor {
        dst: Some(dst),
        op,
        args,
        ints,
        loc,
    }
}

fn pop(dst: LocalId, list: LocalId, loc: Span) -> Inst {
    Inst::ListMethod {
        dst,
        method: "pop".to_string(),
        list,
        args: vec![],
        loc,
    }
}

fn item(dst: LocalId, list: LocalId, index: LocalId) -> Inst {
    Inst::ListGetUnchecked {
        dst,
        list,
        index,
        buffer: None,
    }
}

fn int(dst: LocalId, v: i128) -> Inst {
    Inst::Const {
        dst,
        value: Const::Int(v),
    }
}

fn float(dst: LocalId, v: f64) -> Inst {
    Inst::Const {
        dst,
        value: Const::Float(v),
    }
}

/// Remove computations whose result nothing reads. The way back does not need all of the way forward.
fn remove_dead(f: &mut Func) {
    let pure = |i: &Inst, f: &Func| match i {
        Inst::Const { .. }
        | Inst::Copy { .. }
        | Inst::GetField { .. }
        | Inst::LoadGlobal { .. }
        | Inst::NewStruct { .. }
        | Inst::NewList { .. }
        | Inst::Convert { .. }
        | Inst::ListGetUnchecked { .. }
        | Inst::FuncValue { .. } => true,
        Inst::Unary { src, .. } => f.ty(*src).is_float(),
        Inst::Binary { op, lhs, .. } => {
            f.ty(*lhs).is_float() && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul)
                || op.is_comparison()
        }
        Inst::Tensor {
            dst: Some(_), op, ..
        } => *op != "item",
        _ => false,
    };
    loop {
        let mut read = vec![false; f.locals.len()];
        for b in &f.blocks {
            for i in &b.insts {
                for u in uses(i) {
                    // A variable that only feeds itself is not needed.
                    if def(i) != Some(u) {
                        read[u as usize] = true;
                    }
                }
            }
            for u in term_uses(&b.term) {
                read[u as usize] = true;
            }
        }
        let mut changed = false;
        for b in 0..f.blocks.len() {
            let insts = std::mem::take(&mut f.blocks[b].insts);
            let before = insts.len();
            let kept: Vec<Inst> = insts
                .into_iter()
                .filter(|i| !(def(i).is_some_and(|d| !read[d as usize]) && pure(i, f)))
                .collect();
            changed |= kept.len() != before;
            f.blocks[b].insts = kept;
        }
        if !changed {
            return;
        }
    }
}
