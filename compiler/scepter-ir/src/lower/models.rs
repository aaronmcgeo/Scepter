//! `orb.parameters(m)`, `orb.update(m, grads, opt)`, `orb.save(m, path)` ...: calls that walk a model.
//! A model is any struct; its parameters are the f32 tensors inside it, in the order of the fields, also
//! those in structs and lists in it. For each type that is walked, the lowering writes a function that
//! collects them, one that names them (`layers.0.weight`, the names PyTorch uses) and one that stores new
//! ones. Tensors without items (a bias that is switched off) are not parameters.

use super::*;
use crate::heap::erase;
use scepter_sema::{Prim, shapes};

const I64: Type = Type::Prim(Prim::I64);
const STR: Type = Type::Prim(Prim::Str);
const NONE: Type = Type::Prim(Prim::None);

fn param() -> Type {
    Type::Tensor {
        dtype: Prim::F32,
        dims: shapes::unknown(),
    }
}

fn is_param(t: &Type) -> bool {
    matches!(
        t,
        Type::Tensor {
            dtype: Prim::F32,
            ..
        }
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Walk {
    /// `fn(x: T, out: list[Tensor[f32]])`
    Collect,
    /// `fn(x: T, prefix: str, out: list[str])`
    Name,
    /// `fn(x: T, from: list[Tensor[f32]], at: i64) -> i64`: returns the position after its own.
    /// Every value stays on its device.
    Store,
    /// The same, but every value goes to the device of the one it replaces: files are read on the CPU.
    Load,
}

impl Walk {
    fn stores(self) -> bool {
        matches!(self, Walk::Store | Walk::Load)
    }
}

impl<'a> FnLower<'a> {
    fn has_params(&self, t: &Type, seen: &mut Vec<String>) -> bool {
        match t {
            Type::List(e) => self.has_params(e, seen),
            Type::Struct(n) => {
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                let info = self.sh.checked.struct_info(n);
                info.is_some_and(|s| s.fields.iter().any(|(_, t)| self.has_params(t, seen)))
            }
            t => is_param(t),
        }
    }

    fn call_id(&mut self, func: FuncId, args: Vec<LocalId>, ret: Option<Type>) -> Option<LocalId> {
        let dst = ret.map(|t| self.temp(t));
        self.emit(Inst::Call {
            dst,
            func,
            args,
            loc: Span::default(),
        });
        dst
    }

    fn int(&mut self, v: i128) -> LocalId {
        self.konst(I64, Const::Int(v))
    }

    fn arith(&mut self, op: BinOp, ty: Type, lhs: LocalId, rhs: LocalId) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Binary {
            dst,
            op,
            lhs,
            rhs,
            loc: Span::default(),
        });
        dst
    }

    /// The function that walks values of type `t`.
    fn walk_fn(&mut self, walk: Walk, t: &Type) -> FuncId {
        let key = (walk, t.clone());
        if let Some(f) = self.sh.walks.borrow().get(&key) {
            return *f;
        }
        let k = self.sh.extra.borrow().len();
        let id = (self.sh.func_ids.len() + k) as FuncId;
        self.sh.walks.borrow_mut().insert(key, id);
        let mut f = FnLower::new(self.sh);
        let x = f.temp(t.clone());
        let (args, ret) = match walk {
            Walk::Collect => (vec![f.temp(Type::list(param()))], NONE),
            Walk::Name => (vec![f.temp(STR), f.temp(Type::list(STR))], NONE),
            Walk::Store | Walk::Load => {
                let from = f.temp(Type::list(param()));
                (vec![from, f.var("at", I64)], I64)
            }
        };
        let params: Vec<LocalId> = std::iter::once(x).chain(args.iter().copied()).collect();
        // Hold the place: walking a field may ask for more functions.
        let empty = FnLower::new(self.sh).into_func("", vec![], NONE, Span::default());
        self.sh.extra.borrow_mut().push(empty);
        f.walk_body(walk, x, t, &args);
        let end = Term::Return(walk.stores().then(|| args[1]));
        f.terminate(end);
        let names = ["__params", "__names", "__store", "__load"];
        let name = format!("{}{k}", names[walk as usize]);
        self.sh.extra.borrow_mut()[k] = f.into_func(&name, params, ret, Span::default());
        id
    }

    fn walk_body(&mut self, walk: Walk, x: LocalId, t: &Type, args: &[LocalId]) {
        if let Type::List(e) = t {
            let n = self.temp(I64);
            self.emit(Inst::Builtin {
                dst: Some(n),
                which: Builtin::Len,
                args: vec![x],
                loc: Span::default(),
            });
            let k = self.var("k", I64);
            self.emit(Inst::Const {
                dst: k,
                value: Const::Int(0),
            });
            let (header, body, exit) = (self.new_block(), self.new_block(), self.new_block());
            self.jump_to(header, header);
            let go = self.arith(BinOp::Lt, Self::bool_ty(), k, n);
            self.branch(go, body, exit);
            self.cur = body;
            let v = self.temp((**e).clone());
            self.emit(Inst::ListGetUnchecked {
                dst: v,
                list: x,
                index: k,
                buffer: None,
            });
            let store = |value| Inst::ListSet {
                list: x,
                index: k,
                value,
                loc: Span::default(),
            };
            let label = |f: &mut Self| {
                let dst = f.temp(STR);
                f.emit(Inst::Builtin {
                    dst: Some(dst),
                    which: Builtin::Str,
                    args: vec![k],
                    loc: Span::default(),
                });
                dst
            };
            self.walk_item(walk, v, e, args, &label, &store);
            let one = self.int(1);
            let next = self.arith(BinOp::Add, I64, k, one);
            self.emit(Inst::Copy { dst: k, src: next });
            self.jump_to(header, exit);
            return;
        }
        let Type::Struct(name) = t else { return };
        let fields = match self.sh.checked.struct_info(name) {
            Some(info) => info.fields.clone(),
            None => return,
        };
        for (field, (fname, ft)) in fields.iter().enumerate() {
            let ft = erase(ft);
            if !self.has_params(&ft, &mut vec![]) {
                continue;
            }
            let v = self.temp(ft.clone());
            self.emit(Inst::GetField {
                dst: v,
                obj: x,
                field,
            });
            let store = |value| Inst::SetField {
                obj: x,
                field,
                value,
            };
            let label = |f: &mut Self| f.konst(STR, Const::Str(fname.clone()));
            self.walk_item(walk, v, &ft, args, &label, &store);
        }
    }

    /// One field or list item `v`. `label` makes its name, `store` writes a new value in its place.
    fn walk_item(
        &mut self,
        walk: Walk,
        v: LocalId,
        t: &Type,
        args: &[LocalId],
        label: &dyn Fn(&mut Self) -> LocalId,
        store: &dyn Fn(LocalId) -> Inst,
    ) {
        let loc = Span::default();
        if !is_param(t) {
            let func = self.walk_fn(walk, t);
            let mut all = vec![v];
            all.extend(args);
            if walk == Walk::Name {
                let dot = self.konst(STR, Const::Str(".".to_string()));
                let name = label(self);
                let name = self.arith(BinOp::Add, STR, args[0], name);
                all[1] = self.arith(BinOp::Add, STR, name, dot);
            }
            let next = self.call_id(func, all, walk.stores().then_some(I64));
            if let Some(src) = next {
                self.emit(Inst::Copy { dst: args[1], src });
            }
            return;
        }
        let n = self.tensor_op("numel", I64, vec![v], vec![], loc);
        let zero = self.int(0);
        let some = self.arith(BinOp::Gt, Self::bool_ty(), n, zero);
        let (yes, after) = (self.new_block(), self.new_block());
        self.branch(some, yes, after);
        self.cur = yes;
        match walk {
            Walk::Collect => self.emit(Inst::ListAppend {
                list: args[0],
                value: v,
            }),
            Walk::Name => {
                let name = label(self);
                let value = self.arith(BinOp::Add, STR, args[0], name);
                self.emit(Inst::ListAppend {
                    list: args[1],
                    value,
                });
            }
            Walk::Store | Walk::Load => {
                let new = self.temp(param());
                self.emit(Inst::ListGet {
                    dst: new,
                    list: args[0],
                    index: args[1],
                    loc,
                });
                let mut value = self.tensor_op("replace", param(), vec![new, v], vec![], loc);
                if walk == Walk::Load {
                    value = self.tensor_op("to_as", param(), vec![value, v], vec![], loc);
                }
                self.emit(store(value));
                let one = self.int(1);
                let src = self.arith(BinOp::Add, I64, args[1], one);
                self.emit(Inst::Copy { dst: args[1], src });
            }
        }
        self.jump_to(after, after);
    }

    fn new_list(&mut self, item: Type) -> LocalId {
        let dst = self.temp(Type::list(item));
        self.emit(Inst::NewList { dst, elems: vec![] });
        dst
    }

    fn parameters(&mut self, x: LocalId) -> LocalId {
        let out = self.new_list(param());
        let func = self.walk_fn(Walk::Collect, &self.local_ty(x));
        self.call_id(func, vec![x, out], None);
        out
    }

    fn parameter_names(&mut self, x: LocalId) -> LocalId {
        let out = self.new_list(STR);
        let prefix = self.konst(STR, Const::Str(String::new()));
        let func = self.walk_fn(Walk::Name, &self.local_ty(x));
        self.call_id(func, vec![x, prefix, out], None);
        out
    }

    fn set_parameters(&mut self, walk: Walk, x: LocalId, values: LocalId) {
        let at = self.int(0);
        let func = self.walk_fn(walk, &self.local_ty(x));
        self.call_id(func, vec![x, values, at], Some(I64));
    }

    /// `orb.<op>(model, ...)`. `step`: the optimizer's method, for `update`.
    pub(super) fn model_call(
        &mut self,
        e: &'a Expr,
        op: &str,
        step: &str,
        args: &'a [Arg],
    ) -> LocalId {
        let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
        let list =
            |f: &mut Self, op, args| f.tensor_op(op, Type::list(param()), args, vec![], e.span);
        match op {
            "parameters" => return self.parameters(vals[0]),
            "parameter_names" => return self.parameter_names(vals[0]),
            "set_parameters" => self.set_parameters(Walk::Store, vals[0], vals[1]),
            "update" => {
                let (old, grads) = (self.parameters(vals[0]), self.parameters(vals[1]));
                let func = self.sh.func_ids.get(step).copied().unwrap_or(0);
                let all = vec![vals[2], old, grads];
                if let Some(new) = self.call_id(func, all, Some(Type::list(param()))) {
                    self.set_parameters(Walk::Store, vals[0], new);
                }
            }
            "save" => {
                let (names, values) = (self.parameter_names(vals[0]), self.parameters(vals[0]));
                self.emit(Inst::Tensor {
                    dst: None,
                    op: "save_tensors",
                    args: vec![vals[1], names, values],
                    ints: vec![],
                    loc: e.span,
                });
            }
            _ => {
                let names = self.parameter_names(vals[0]);
                let values = list(self, "load_tensors", vec![vals[1], names]);
                self.set_parameters(Walk::Load, vals[0], values);
            }
        }
        self.konst(NONE, Const::None)
    }
}
