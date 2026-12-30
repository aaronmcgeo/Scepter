//! The SIR validator. It runs after the lowering and after every pass, so a bug in either shows up
//! as a clear message here and not as a crash in the C compiler.
//!
//! It checks that every id is in range, that every instruction is well typed, that every block ends
//! in a terminator that jumps to a real block, and (by a data-flow analysis) that no local is read
//! before it has been assigned on every path that reaches the read.

use scepter_sema::{Prim, Type};
use scepter_syntax::ast::{BinOp, UnOp};

use crate::heap::same_type;
use crate::sir::{Builtin, Const, Func, Inst, LocalId, Program, Term};

/// Check a whole program. Returns every problem found, each saying which function and block.
pub fn validate(program: &Program) -> Result<(), Vec<String>> {
    let mut problems = Vec::new();
    if program.main as usize >= program.funcs.len() {
        problems.push("`main` is not a function of the program".to_string());
    }
    for (fi, func) in program.funcs.iter().enumerate() {
        let mut v = FuncValidator {
            program,
            func,
            problems: Vec::new(),
        };
        v.run();
        for p in v.problems {
            problems.push(format!("fn {} (#{fi}): {p}", func.name));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The locals an instruction reads.
pub fn uses(inst: &Inst) -> Vec<LocalId> {
    match inst {
        Inst::Const { .. }
        | Inst::LoadGlobal { .. }
        | Inst::FuncValue { .. }
        | Inst::NewMap { .. } => vec![],
        Inst::MapGet { map, key, .. } => vec![*map, *key],
        Inst::MapSet { map, key, value } => vec![*map, *key, *value],
        Inst::MapMethod { map, args, .. } => {
            std::iter::once(*map).chain(args.iter().copied()).collect()
        }
        Inst::Copy { src, .. }
        | Inst::Unary { src, .. }
        | Inst::Convert { src, .. }
        | Inst::EnumTag { src, .. }
        | Inst::EnumPayload { src, .. }
        | Inst::StoreGlobal { src, .. }
        | Inst::Dup { src }
        | Inst::Drop { src }
        | Inst::Forget { src }
        | Inst::Move { src, .. } => vec![*src],
        Inst::StrAppend { dst, rhs } => vec![*dst, *rhs],
        Inst::TensorUpdate { dst, args, .. } => {
            std::iter::once(*dst).chain(args.iter().copied()).collect()
        }
        Inst::Kernel { args, scalars, .. } => [args.clone(), scalars.clone()].concat(),
        Inst::Binary { lhs, rhs, .. } | Inst::Wrapping { lhs, rhs, .. } => vec![*lhs, *rhs],
        Inst::Suspect {
            marks, lhs, rhs, ..
        } => vec![*marks, *lhs, *rhs],
        Inst::IndexFits { cur, stop, all, .. } => {
            let mut v = vec![*cur, *stop];
            v.extend(all.iter().flat_map(|x| x.locals()));
            v
        }
        Inst::PieceEnd { cur, stop, .. } => vec![*cur, *stop],
        Inst::SumFits {
            start,
            sizes,
            from,
            to,
            ..
        } => vec![*start, *sizes, *from, *to],
        Inst::Builtin { args, .. }
        | Inst::Call { args, .. }
        | Inst::Vec { args, .. }
        | Inst::Tensor { args, .. }
        | Inst::Py { args, .. }
        | Inst::Intrinsic { args, .. } => args.clone(),
        Inst::NewStruct { fields, .. } => fields.clone(),
        Inst::NewList { elems, .. } => elems.clone(),
        Inst::NewEnum { payload, .. } => payload.clone(),
        Inst::GetField { obj, .. } => vec![*obj],
        Inst::SetField { obj, value, .. } => vec![*obj, *value],
        Inst::ListGet { list, index, .. } | Inst::ListGetUnchecked { list, index, .. } => {
            vec![*list, *index]
        }
        Inst::ListSet {
            list, index, value, ..
        }
        | Inst::ListSetUnchecked {
            list, index, value, ..
        } => vec![*list, *index, *value],
        Inst::LoopGuard {
            cur,
            stop,
            accesses,
            distinct,
            ..
        } => {
            let mut v = vec![*cur, *stop];
            for a in accesses {
                v.push(a.list);
                v.extend(a.row.iter().flat_map(|r| r.locals()));
                v.extend(a.index.locals());
            }
            for b in distinct.iter().flat_map(|(a, b)| [a, b]) {
                v.push(b.list);
                v.extend(b.row.iter().flat_map(|r| r.locals()));
            }
            v
        }
        Inst::ListAppend { list, value } => vec![*list, *value],
        Inst::ListCopy { list, .. } => vec![*list],
        Inst::ListMethod { list, args, .. } => {
            std::iter::once(*list).chain(args.iter().copied()).collect()
        }
        Inst::RangeContinues {
            cur, stop, step, ..
        }
        | Inst::RangeAdvance {
            cur, stop, step, ..
        } => {
            vec![*cur, *stop, *step]
        }
    }
}

const PY: Type = Type::Prim(Prim::Py);

/// The local an instruction writes, if any.
pub fn def(inst: &Inst) -> Option<LocalId> {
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
        | Inst::LoopGuard { dst, .. }
        | Inst::Wrapping { dst, .. }
        | Inst::Suspect { marks: dst, .. }
        | Inst::IndexFits { dst, .. }
        | Inst::PieceEnd { dst, .. }
        | Inst::SumFits { dst, .. }
        | Inst::NewEnum { dst, .. }
        | Inst::EnumTag { dst, .. }
        | Inst::EnumPayload { dst, .. }
        | Inst::LoadGlobal { dst, .. }
        | Inst::FuncValue { dst, .. }
        | Inst::RangeContinues { dst, .. }
        | Inst::RangeAdvance { dst, .. }
        | Inst::Move { dst, .. }
        | Inst::StrAppend { dst, .. }
        | Inst::TensorUpdate { dst, .. }
        | Inst::Kernel { dst, .. }
        | Inst::Intrinsic { dst, .. }
        | Inst::Py { dst, .. }
        | Inst::ListMethod { dst, .. }
        | Inst::NewMap { dst }
        | Inst::MapGet { dst, .. }
        | Inst::MapMethod { dst, .. } => Some(*dst),
        Inst::Builtin { dst, .. }
        | Inst::Call { dst, .. }
        | Inst::Vec { dst, .. }
        | Inst::Tensor { dst, .. } => *dst,
        Inst::SetField { .. }
        | Inst::ListSet { .. }
        | Inst::ListSetUnchecked { .. }
        | Inst::ListAppend { .. }
        | Inst::StoreGlobal { .. }
        | Inst::Dup { .. }
        | Inst::Drop { .. }
        | Inst::Forget { .. }
        | Inst::MapSet { .. } => None,
    }
}

/// The locals a terminator reads.
pub fn term_uses(term: &Term) -> Vec<LocalId> {
    match term {
        Term::Branch { cond, .. } => vec![*cond],
        Term::Switch { value, .. } => vec![*value],
        Term::Return(Some(v)) => vec![*v],
        _ => vec![],
    }
}

/// The blocks a terminator can jump to.
pub fn successors(term: &Term) -> Vec<u32> {
    match term {
        Term::Jump(b) => vec![*b],
        Term::Branch {
            then_block,
            else_block,
            ..
        } => vec![*then_block, *else_block],
        Term::Switch { cases, default, .. } => {
            let mut v: Vec<u32> = cases.iter().map(|(_, b)| *b).collect();
            v.push(*default);
            v
        }
        Term::Return(_) | Term::Trap { .. } | Term::Unreachable => vec![],
    }
}

struct FuncValidator<'a> {
    program: &'a Program,
    func: &'a Func,
    problems: Vec<String>,
}

impl FuncValidator<'_> {
    fn fail(&mut self, block: usize, msg: impl Into<String>) {
        self.problems.push(format!("b{block}: {}", msg.into()));
    }

    fn run(&mut self) {
        let f = self.func;
        if f.blocks.is_empty() {
            self.problems.push("no blocks".to_string());
            return;
        }
        let nlocals = f.locals.len() as u32;
        for (bi, block) in f.blocks.iter().enumerate() {
            for inst in &block.insts {
                for l in uses(inst).into_iter().chain(def(inst)) {
                    if l >= nlocals {
                        self.fail(bi, format!("local {l} does not exist"));
                    }
                }
                self.check_inst(bi, inst);
            }
            for l in term_uses(&block.term) {
                if l >= nlocals {
                    self.fail(bi, format!("local {l} does not exist"));
                }
            }
            for s in successors(&block.term) {
                if s as usize >= f.blocks.len() {
                    self.fail(bi, format!("jumps to block {s}, which does not exist"));
                }
            }
            self.check_term(bi, &block.term);
        }
        // In a gradient, the way back only reads what the way forward assigned, on the same path:
        // more than this check can see. (Locals start empty.)
        if self.problems.is_empty() && f.grad_of.is_none() {
            self.check_definite_assignment();
        }
    }

    fn ty(&self, l: LocalId) -> &Type {
        &self.func.locals[l as usize].ty
    }

    fn check_term(&mut self, bi: usize, term: &Term) {
        match term {
            Term::Branch { cond, .. } => {
                if *self.ty(*cond) != Type::Prim(Prim::Bool) {
                    self.fail(bi, format!("branch on a {}, not a bool", self.ty(*cond)));
                }
            }
            Term::Switch { value, .. } => {
                if *self.ty(*value) != Type::Prim(Prim::I64) {
                    self.fail(bi, "switch on something that is not an i64");
                }
            }
            Term::Return(v) => match v {
                Some(v) => {
                    if !same_type(self.ty(*v), &self.func.ret) {
                        let msg = format!("returns a {}, expected {}", self.ty(*v), self.func.ret);
                        self.fail(bi, msg);
                    }
                }
                None => {
                    if !self.func.ret.is_none() {
                        let msg = format!("returns nothing, expected {}", self.func.ret);
                        self.fail(bi, msg);
                    }
                }
            },
            _ => {}
        }
    }

    fn check_inst(&mut self, bi: usize, inst: &Inst) {
        let same = |v: &mut Self, a: LocalId, b: LocalId, what: &str| {
            if !same_type(v.ty(a), v.ty(b)) {
                let msg = format!("{what}: {} vs {}", v.ty(a), v.ty(b));
                v.fail(bi, msg);
            }
        };
        match inst {
            Inst::Const { dst, value } => {
                let t = self.ty(*dst).clone();
                let ok = match value {
                    Const::Int(_) => t.is_numeric(),
                    Const::Float(_) => t.is_float(),
                    Const::Bool(_) => t == Type::Prim(Prim::Bool),
                    Const::Str(_) => t == Type::Prim(Prim::Str),
                    Const::None => t.is_none(),
                    Const::Empty => t.prim().is_none(),
                };
                if !ok {
                    self.fail(bi, format!("constant {value} cannot have type {t}"));
                }
            }
            Inst::Copy { dst, src } => same(self, *dst, *src, "copy between different types"),
            Inst::Unary { dst, op, src, .. } => {
                same(self, *dst, *src, "unary result type");
                let ok = match op {
                    UnOp::Not => *self.ty(*src) == Type::Prim(Prim::Bool),
                    UnOp::Neg => self.ty(*src).is_numeric(),
                    UnOp::BitNot => self.ty(*src).is_int(),
                };
                if !ok {
                    self.fail(bi, format!("`{}` on a {}", op.symbol(), self.ty(*src)));
                }
            }
            Inst::Binary {
                dst, op, lhs, rhs, ..
            } => {
                same(self, *lhs, *rhs, "operands of different types");
                if matches!(op, BinOp::And | BinOp::Or) {
                    self.fail(bi, "`and`/`or` must be lowered to branches");
                } else if let Type::Vec(p, n) = self.ty(*lhs).clone() {
                    // Lane by lane: arithmetic keeps the type, a comparison gives a mask (DQ-66).
                    let want = if op.is_comparison() {
                        Type::Vec(p.mask(), n)
                    } else {
                        Type::Vec(p, n)
                    };
                    if *self.ty(*dst) != want {
                        let msg = format!("`{}` on {} gives {want}", op.symbol(), self.ty(*lhs));
                        self.fail(bi, msg);
                    }
                } else if op.is_comparison() {
                    if *self.ty(*dst) != Type::Prim(Prim::Bool) {
                        self.fail(bi, "a comparison must produce a bool");
                    }
                } else {
                    same(self, *dst, *lhs, "result type differs from the operands");
                }
            }
            Inst::Convert { src, dst, .. } => {
                if !self.ty(*src).is_numeric() || !self.ty(*dst).is_numeric() {
                    self.fail(bi, "conversion of something that is not a number");
                }
            }
            Inst::Vec { op, args, .. } => {
                let vec = |l: &LocalId| matches!(self.ty(*l), Type::Vec(..));
                let ok = match *op {
                    "load" => matches!(self.ty(args[0]), Type::List(_)),
                    "store" => matches!(self.ty(args[0]), Type::List(_)) && vec(&args[2]),
                    "fill" => self.ty(args[0]).is_numeric(),
                    "fma" => args.len() == 3 && args.iter().all(vec),
                    // The mask of `select` comes first, then the two sets of values.
                    "select" => args.len() == 3 && args.iter().all(vec),
                    _ => vec(&args[0]),
                };
                if !ok {
                    self.fail(bi, format!("vec {op} on the wrong types"));
                }
            }
            Inst::Wrapping { dst, lhs, rhs, .. } => {
                if !self.ty(*lhs).is_int()
                    || self.ty(*lhs) != self.ty(*rhs)
                    || self.ty(*dst) != self.ty(*lhs)
                {
                    self.fail(bi, "arithmetic without checks on different types");
                }
            }
            Inst::Suspect {
                marks, lhs, rhs, ..
            } => {
                let bits = |l: &LocalId| self.ty(*l).prim().filter(|p| p.is_int()).map(Prim::bits);
                if bits(marks).is_none() || bits(marks) != bits(lhs) || bits(lhs) != bits(rhs) {
                    self.fail(bi, "marks of another width than the numbers");
                }
            }
            Inst::SumFits {
                start,
                sizes,
                from,
                to,
                ..
            } => {
                let i64s = [from, to]
                    .iter()
                    .all(|l| *self.ty(**l) == Type::Prim(Prim::I64));
                if self.ty(*start) != self.ty(*sizes) || !self.ty(*start).is_int() || !i64s {
                    self.fail(bi, "a check of a sum on the wrong types");
                }
            }
            Inst::LoopGuard { cur, stop, .. }
            | Inst::IndexFits { cur, stop, .. }
            | Inst::PieceEnd { cur, stop, .. } => {
                for l in [cur, stop] {
                    if *self.ty(*l) != Type::Prim(Prim::I64) {
                        self.fail(bi, "a loop guard on something that is not an i64");
                    }
                }
            }
            Inst::Call {
                dst, func, args, ..
            } => {
                let Some(callee) = self.program.funcs.get(*func as usize) else {
                    self.fail(bi, format!("call of function {func}, which does not exist"));
                    return;
                };
                if callee.params.len() != args.len() {
                    let msg = format!(
                        "{} takes {} arguments, got {}",
                        callee.name,
                        callee.params.len(),
                        args.len()
                    );
                    self.fail(bi, msg);
                    return;
                }
                for (p, a) in callee.params.iter().zip(args) {
                    if !same_type(callee.ty(*p), self.ty(*a)) {
                        let msg = format!(
                            "argument of type {} where {} expects {}",
                            self.ty(*a),
                            callee.name,
                            callee.ty(*p)
                        );
                        self.fail(bi, msg);
                    }
                }
                if let Some(d) = dst
                    && !same_type(self.ty(*d), &callee.ret)
                {
                    let msg = format!(
                        "{} returns {}, stored as {}",
                        callee.name,
                        callee.ret,
                        self.ty(*d)
                    );
                    self.fail(bi, msg);
                }
            }
            Inst::Builtin { which, args, .. } => {
                let want = match which {
                    Builtin::Print => None,
                    Builtin::Min | Builtin::Max => Some(2),
                    _ => Some(1),
                };
                if want.is_some_and(|n| n != args.len()) {
                    self.fail(
                        bi,
                        format!("{} has the wrong number of arguments", which.name()),
                    );
                }
            }
            Inst::NewStruct { dst, fields, .. } => {
                let Type::Struct(name) = self.ty(*dst) else {
                    self.fail(bi, "new struct stored in something that is not a struct");
                    return;
                };
                let Some(def) = self.program.structs.iter().find(|s| &s.name == name) else {
                    self.fail(bi, format!("unknown struct {name}"));
                    return;
                };
                if def.fields.len() != fields.len() {
                    self.fail(
                        bi,
                        format!(
                            "{name} has {} fields, got {}",
                            def.fields.len(),
                            fields.len()
                        ),
                    );
                    return;
                }
                for ((_, t), f) in def.fields.iter().zip(fields) {
                    if !same_type(t, self.ty(*f)) {
                        let msg = format!("field of type {t} given a {}", self.ty(*f));
                        self.fail(bi, msg);
                    }
                }
            }
            Inst::NewList { dst, elems } => {
                let Type::List(elem) = self.ty(*dst).clone() else {
                    self.fail(bi, "new list stored in something that is not a list");
                    return;
                };
                for e in elems {
                    if !same_type(self.ty(*e), &elem) {
                        let msg = format!("list of {elem} given a {}", self.ty(*e));
                        self.fail(bi, msg);
                    }
                }
            }
            Inst::ListGet {
                dst, list, index, ..
            }
            | Inst::ListGetUnchecked {
                dst, list, index, ..
            } => {
                match self.ty(*list) {
                    Type::List(elem) if same_type(elem, self.ty(*dst)) => {}
                    other => {
                        let msg = format!("indexing a {other} into a {}", self.ty(*dst));
                        self.fail(bi, msg);
                    }
                }
                if !self.ty(*index).is_int() {
                    self.fail(bi, "list index is not an integer");
                }
            }
            Inst::ListSet { list, value, .. }
            | Inst::ListSetUnchecked { list, value, .. }
            | Inst::ListAppend { list, value } => match self.ty(*list) {
                Type::List(elem) if same_type(elem, self.ty(*value)) => {}
                other => {
                    let msg = format!("storing a {} into a {other}", self.ty(*value));
                    self.fail(bi, msg);
                }
            },
            Inst::ListCopy { dst, list } => same(self, *dst, *list, "list copy"),
            Inst::NewEnum {
                dst,
                variant,
                payload,
            } => {
                let t = self.ty(*dst).clone();
                let variants = self.variants(&t);
                match variants.and_then(|v| v.get(*variant).cloned()) {
                    None => self.fail(bi, format!("variant {variant} does not exist in {t}")),
                    Some((_, ptypes)) => {
                        if ptypes.len() != payload.len() {
                            self.fail(
                                bi,
                                format!("variant {variant} of {t} carries {} values", ptypes.len()),
                            );
                            return;
                        }
                        for (pt, p) in ptypes.iter().zip(payload) {
                            if !same_type(pt, self.ty(*p)) {
                                let msg = format!("payload of type {pt} given a {}", self.ty(*p));
                                self.fail(bi, msg);
                            }
                        }
                    }
                }
            }
            Inst::EnumPayload {
                dst,
                src,
                variant,
                index,
            } => {
                let t = self.ty(*src).clone();
                let found = self
                    .variants(&t)
                    .and_then(|v| v.get(*variant).cloned())
                    .and_then(|(_, p)| p.get(*index).cloned());
                match found {
                    Some(pt) if same_type(&pt, self.ty(*dst)) => {}
                    _ => self.fail(bi, format!("bad payload read of variant {variant} of {t}")),
                }
            }
            Inst::GetField { dst, obj, field } => match self.field_type(*obj, *field) {
                Some(t) if same_type(&t, self.ty(*dst)) => {}
                _ => self.fail(bi, "bad field read"),
            },
            Inst::SetField { obj, field, value } => match self.field_type(*obj, *field) {
                Some(t) if same_type(&t, self.ty(*value)) => {}
                _ => self.fail(bi, "bad field write"),
            },
            Inst::LoadGlobal { dst, id } | Inst::StoreGlobal { id, src: dst } => {
                match self.program.globals.get(*id as usize) {
                    Some(g) if same_type(&g.ty, self.ty(*dst)) => {}
                    _ => self.fail(bi, "bad global access"),
                }
            }
            Inst::EnumTag { dst, .. } => {
                if *self.ty(*dst) != Type::Prim(Prim::I64) {
                    self.fail(bi, "an enum tag is an i64");
                }
            }
            Inst::RangeContinues {
                dst,
                cur,
                stop,
                step,
            } => {
                if *self.ty(*dst) != Type::Prim(Prim::Bool) {
                    self.fail(bi, "range_continues makes a bool");
                }
                same(self, *cur, *stop, "range bounds");
                same(self, *cur, *step, "range step");
            }
            Inst::RangeAdvance {
                dst,
                cur,
                stop,
                step,
            } => {
                same(self, *dst, *cur, "range counter");
                same(self, *cur, *stop, "range bounds");
                same(self, *cur, *step, "range step");
            }
            Inst::Move { dst, src } => same(self, *dst, *src, "move between different types"),
            Inst::StrAppend { dst, rhs } => {
                for l in [dst, rhs] {
                    if *self.ty(*l) != Type::Prim(scepter_sema::Prim::Str) {
                        self.fail(bi, "append on something that is not a str");
                    }
                }
            }
            Inst::NewMap { dst } => {
                if !matches!(self.ty(*dst), Type::Dict(..) | Type::Set(_)) {
                    self.fail(bi, "a new map that is not a dict or a set");
                }
            }
            Inst::MapGet { dst, map, key, .. } => match self.ty(*map) {
                Type::Dict(k, v) if **k == *self.ty(*key) && same_type(v, self.ty(*dst)) => {}
                _ => self.fail(bi, "a map read with the wrong types"),
            },
            Inst::MapSet { map, key, value } => match self.ty(*map) {
                Type::Dict(k, v) if **k == *self.ty(*key) && same_type(v, self.ty(*value)) => {}
                _ => self.fail(bi, "a map store with the wrong types"),
            },
            Inst::MapMethod { map, .. } => {
                if !matches!(self.ty(*map), Type::Dict(..) | Type::Set(_)) {
                    self.fail(bi, "a map method on something that is not a dict or a set");
                }
            }
            Inst::ListMethod { list, .. } => {
                if !matches!(self.ty(*list), Type::List(_)) {
                    self.fail(bi, "a list method on something that is not a list");
                }
            }
            Inst::Intrinsic { dst, name, args } => {
                match scepter_sema::intrinsics::intrinsic(name) {
                    Some((params, ret)) => {
                        let ok = args.len() == params.len()
                            && args.iter().zip(&params).all(|(a, p)| self.ty(*a) == p);
                        if !ok {
                            self.fail(bi, format!("bad arguments for intrinsic {name}"));
                        }
                        if *self.ty(*dst) != ret {
                            self.fail(bi, format!("bad result type for intrinsic {name}"));
                        }
                    }
                    None => self.fail(bi, format!("unknown intrinsic {name}")),
                }
            }
            Inst::Py {
                dst,
                op,
                args,
                func,
                ..
            } => {
                let ok = match *op {
                    // From a value of the program to an object
                    "from_int" | "from_uint" | "from_float" | "from_bool" | "from_str"
                    | "numpy" | "torch" | "import" => args.iter().all(|a| *self.ty(*a) != PY),
                    "hold" | "let_go" | "wrong" | "try" | "end_try" | "raised" | "caught"
                    | "set_aside" | "kept_int" | "kept_float" => args.is_empty(),
                    "from_struct" | "give_numpy" => args.iter().all(|a| *self.ty(*a) != PY),
                    // The object, and then numbers and texts
                    op if op.starts_with("arg_") => args
                        .iter()
                        .enumerate()
                        .all(|(i, a)| (*self.ty(*a) == PY) == (i == 0)),
                    "keep_int" | "keep_float" => {
                        let want = if *op == "keep_int" {
                            Prim::I64
                        } else {
                            Prim::F64
                        };
                        args.len() == 1 && *self.ty(args[0]) == Type::Prim(want)
                    }
                    "argument" | "peek" | "given" => args.len() == 2 && *self.ty(args[0]) == PY,
                    "func" => func.is_some(),
                    "attr" | "set_attr" | "call" | "try_call" => {
                        args.len() > 1
                            && args.iter().enumerate().all(|(i, a)| {
                                *self.ty(*a) == if i == 1 { Type::Prim(Prim::Str) } else { PY }
                            })
                    }
                    _ => args.iter().all(|a| *self.ty(*a) == PY),
                };
                let gives_object = !matches!(
                    *op,
                    "truth"
                        | "there"
                        | "failed"
                        | "wrong"
                        | "given"
                        | "is_none"
                        | "len"
                        | "set_attr"
                        | "set_item"
                        | "list_add"
                        | "set_add"
                        | "from_numpy"
                        | "from_torch"
                        | "hold"
                        | "let_go"
                        | "try"
                        | "end_try"
                        | "raised"
                        | "put_back"
                        | "keep_int"
                        | "kept_int"
                        | "keep_float"
                        | "kept_float"
                ) && !op.starts_with("to_")
                    && (!op.starts_with("arg_") || *op == "arg_items")
                    && !op.starts_with("error_");
                if !ok || (*self.ty(*dst) == PY) != gives_object {
                    self.fail(bi, format!("py {op} on the wrong types"));
                }
            }
            Inst::Kernel {
                dst,
                kernel,
                args,
                scalars,
                reduce,
                ..
            } => {
                let is = |l: &LocalId, p: Prim| matches!(self.ty(*l), Type::Tensor { dtype, .. } if *dtype == p);
                let ok = self.program.kernels.get(*kernel as usize).is_some_and(|k| {
                    k.inputs.len() == args.len()
                        && k.scalars == scalars.len()
                        && args.iter().zip(&k.inputs).all(|(a, p)| is(a, *p))
                        && scalars.iter().all(|s| self.ty(*s).is_numeric())
                        && is(dst, k.out())
                });
                if !ok || reduce.is_some_and(|r| !matches!(r.op, "sum" | "mean" | "max" | "min")) {
                    self.fail(bi, "a kernel with the wrong arguments");
                }
            }
            Inst::TensorUpdate { dst, op, args, .. } => {
                let value = if *op == "set" { args[1] } else { args[0] };
                same(self, *dst, value, "tensor update");
                if !matches!(*op, "set" | "accumulate" | "add_slice" | "add_item") {
                    self.fail(bi, format!("unknown tensor update {op}"));
                }
            }
            Inst::Tensor { op, args, .. } => {
                let of = |k: usize| args.get(k).map(|a| self.ty(*a));
                let tensor = |k: usize| matches!(of(k), Some(Type::Tensor { .. }));
                let ok = match *op {
                    "add" | "sub" | "mul" | "div" | "pow" | "maximum" | "minimum" | "lt" | "le"
                    | "gt" | "ge" | "eq" | "ne" | "matmul" => {
                        tensor(0)
                            && tensor(1)
                            && of(0).zip(of(1)).is_some_and(|(a, b)| same_type(a, b))
                    }
                    "where" => tensor(0) && tensor(1) && tensor(2),
                    "zeros" | "ones" | "full" | "rand" | "randn" | "arange" | "scalar" => {
                        !tensor(0)
                    }
                    "none" | "taken" | "step_begin" | "step_end" | "memory" => args.is_empty(),
                    "tensor" | "concat" | "stack" | "device" | "map" | "neurons" => args.len() == 1,
                    "save_tensors" => args.len() == 3,
                    "load_tensors" => args.len() == 2,
                    "concat_back" => args.len() == 2,
                    _ => tensor(0),
                };
                if !ok {
                    self.fail(bi, format!("tensor {op} on the wrong types"));
                }
            }
            Inst::FuncValue { .. } | Inst::Dup { .. } | Inst::Drop { .. } | Inst::Forget { .. } => {
            }
        }
    }

    fn variants(&self, t: &Type) -> Option<Vec<(String, Vec<Type>)>> {
        match t {
            Type::Enum(name) => self
                .program
                .enums
                .iter()
                .find(|e| &e.name == name)
                .map(|e| e.variants.clone()),
            Type::Option(e) => Some(vec![
                ("Some".to_string(), vec![(**e).clone()]),
                ("Nothing".to_string(), vec![]),
            ]),
            Type::Result(ok, err) => Some(vec![
                ("Ok".to_string(), vec![(**ok).clone()]),
                ("Err".to_string(), vec![(**err).clone()]),
            ]),
            _ => None,
        }
    }

    fn field_type(&self, obj: LocalId, field: usize) -> Option<Type> {
        let Type::Struct(name) = self.ty(obj) else {
            return None;
        };
        let def = self.program.structs.iter().find(|s| &s.name == name)?;
        def.fields.get(field).map(|(_, t)| t.clone())
    }

    /// A forward "definitely assigned" analysis: at every read, the local has been written on every
    /// path from the function entry.
    fn check_definite_assignment(&mut self) {
        let f = self.func;
        let n = f.locals.len();
        let nb = f.blocks.len();
        // in_sets[b]: None means "not reached yet" (the top of the lattice: everything assigned).
        let mut in_sets: Vec<Option<Vec<bool>>> = vec![None; nb];
        let mut entry = vec![false; n];
        for p in &f.params {
            entry[*p as usize] = true;
        }
        in_sets[0] = Some(entry);
        let mut work = vec![0usize];
        while let Some(b) = work.pop() {
            let Some(mut cur) = in_sets[b].clone() else {
                continue;
            };
            for inst in &f.blocks[b].insts {
                if let Some(d) = def(inst) {
                    cur[d as usize] = true;
                }
            }
            for s in successors(&f.blocks[b].term) {
                let s = s as usize;
                let merged = match &in_sets[s] {
                    None => cur.clone(),
                    Some(old) => old.iter().zip(&cur).map(|(a, b)| *a && *b).collect(),
                };
                if in_sets[s].as_ref() != Some(&merged) {
                    in_sets[s] = Some(merged);
                    work.push(s);
                }
            }
        }
        for (bi, block) in f.blocks.iter().enumerate() {
            let Some(mut cur) = in_sets[bi].clone() else {
                continue;
            }; // an unreachable block
            for inst in &block.insts {
                // A drop of a local that was never assigned is fine: it holds nothing.
                let reads = if matches!(inst, Inst::Drop { .. } | Inst::Forget { .. }) {
                    vec![]
                } else {
                    uses(inst)
                };
                for u in reads {
                    if !cur[u as usize] {
                        let msg = format!("`{}` is read before it is assigned", self.describe(u));
                        self.fail(bi, msg);
                    }
                }
                if let Some(d) = def(inst) {
                    cur[d as usize] = true;
                }
            }
            for u in term_uses(&block.term) {
                if !cur[u as usize] {
                    let msg = format!("`{}` is read before it is assigned", self.describe(u));
                    self.fail(bi, msg);
                }
            }
        }
    }

    fn describe(&self, l: LocalId) -> String {
        let local = &self.func.locals[l as usize];
        if local.name.is_empty() {
            format!("t{l}")
        } else {
            local.name.clone()
        }
    }
}
