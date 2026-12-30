//! Objects of Python (docs/python.md): every operation on one is an `Inst::Py`, a call into runtime/python/.
//!
//! Lists, dicts and options are converted here, item by item, with the instructions that every program uses for them. So the
//! runtime only has to know numbers, texts and tensors.

use super::*;
use scepter_sema::Prim;

pub(super) const PY: Type = Type::Prim(Prim::Py);
pub(super) const STR: Type = Type::Prim(Prim::Str);
const I64: Type = Type::Prim(Prim::I64);
const U64: Type = Type::Prim(Prim::U64);
pub(super) const F64: Type = Type::Prim(Prim::F64);
const BOOL: Type = Type::Prim(Prim::Bool);
pub(super) const NONE: Type = Type::Prim(Prim::None);

fn operation(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::FloorDiv => "floordiv",
        BinOp::Mod => "mod",
        BinOp::Pow => "pow",
        BinOp::MatMul => "matmul",
        BinOp::BitAnd => "and",
        BinOp::BitOr => "or",
        BinOp::BitXor => "xor",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
        BinOp::Eq => "eq",
        BinOp::Ne => "ne",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        // Both are branches and never get here.
        BinOp::And | BinOp::Or => "and",
    }
}

impl<'a> FnLower<'a> {
    pub(super) fn is_py(&self, x: LocalId) -> bool {
        self.locals[x as usize].ty == PY
    }

    pub(super) fn py(
        &mut self,
        op: &'static str,
        ty: Type,
        args: Vec<LocalId>,
        loc: Span,
    ) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Py {
            dst,
            op,
            args,
            func: None,
            loc,
        });
        dst
    }

    fn text(&mut self, s: &str) -> LocalId {
        self.konst(STR, Const::Str(s.to_string()))
    }

    /// A condition: an object counts as true or false as it does in Python.
    pub(super) fn cond(&mut self, e: &'a Expr) -> LocalId {
        let v = self.expr(e);
        if self.is_py(v) {
            return self.py("truth", BOOL, vec![v], e.span);
        }
        v
    }

    /// An argument for Python: also a slice, several indexes, or a function of the program.
    pub(super) fn py_arg(&mut self, e: &'a Expr) -> LocalId {
        match &e.kind {
            ExprKind::Tuple(items) => {
                let items = items.iter().map(|i| self.py_arg(i)).collect();
                self.py("tuple", PY, items, e.span)
            }
            ExprKind::List(items) => {
                let list = self.py("new_list", PY, vec![], e.span);
                for i in items {
                    let item = self.py_arg(i);
                    self.py("list_add", NONE, vec![list, item], e.span);
                }
                list
            }
            ExprKind::Slice(parts) => {
                let parts = parts
                    .iter()
                    .map(|p| match p {
                        Some(p) => self.py_arg(p),
                        None => self.py("none", PY, vec![], e.span),
                    })
                    .collect();
                self.py("slice", PY, parts, e.span)
            }
            ExprKind::Name(name) if self.sh.checked.names.get(&e.id) == Some(&NameKind::Func) => {
                let func = self.callback(name);
                let label = self.text(name);
                let count = self.sh.checked.func(name).map_or(0, |f| f.params.len());
                let count = self.konst(I64, Const::Int(count as i128));
                // Does it stop when something in it raises an exception inside of a `try`?
                let stops = self.sh.checked.in_try.contains(name);
                let stops = self.konst(BOOL, Const::Bool(stops));
                let dst = self.temp(PY);
                self.emit(Inst::Py {
                    dst,
                    op: "func",
                    args: vec![label, count, stops],
                    func: Some(func),
                    loc: e.span,
                });
                dst
            }
            _ => {
                let v = self.as_it_is(e);
                self.make_object(v, e.span)
            }
        }
    }

    /// `v` as an object of Python.
    pub(super) fn make_object(&mut self, v: LocalId, loc: Span) -> LocalId {
        let ty = self.local_ty(v);
        match &ty {
            Type::Prim(p) => match p {
                Prim::Py => v,
                Prim::None => self.py("none", PY, vec![], loc),
                Prim::Bool => self.py("from_bool", PY, vec![v], loc),
                Prim::Str => self.py("from_str", PY, vec![v], loc),
                Prim::U64 => self.py("from_uint", PY, vec![v], loc),
                p if p.is_float() => {
                    let v = self.widened(v, F64, loc);
                    self.py("from_float", PY, vec![v], loc)
                }
                _ => {
                    let v = self.widened(v, I64, loc);
                    self.py("from_int", PY, vec![v], loc)
                }
            },
            Type::Tensor { .. } => self.py("numpy", PY, vec![v], loc),
            Type::List(e) => {
                let list = self.py("new_list", PY, vec![], loc);
                self.each(v, e, |f, item| {
                    let item = f.make_object(item, loc);
                    f.py("list_add", NONE, vec![list, item], loc);
                });
                list
            }
            Type::Set(k) => {
                let out = self.py("new_set", PY, vec![], loc);
                let items = self.parts(v, "items", k);
                self.each(items, k, |f, item| {
                    let object = f.make_object(item, loc);
                    f.py("set_add", NONE, vec![out, object], loc);
                });
                out
            }
            Type::Dict(k, value) => {
                // Both at once, before anything of Python runs.
                let out = self.py("new_dict", PY, vec![], loc);
                let keys = self.parts(v, "keys", k);
                let values = self.parts(v, "values", value);
                let (value, at) = ((**value).clone(), self.temp(I64));
                self.emit(Inst::Const {
                    dst: at,
                    value: Const::Int(0),
                });
                self.each(keys, k, |f, key| {
                    let dst = f.temp(value);
                    f.emit(Inst::ListGetUnchecked {
                        dst,
                        list: values,
                        index: at,
                        buffer: None,
                    });
                    let one = f.konst(I64, Const::Int(1));
                    f.emit(Inst::Binary {
                        dst: at,
                        op: BinOp::Add,
                        lhs: at,
                        rhs: one,
                        loc: Span::default(),
                    });
                    let object = f.make_object(key, loc);
                    let item = f.make_object(dst, loc);
                    f.py("set_item", NONE, vec![out, object, item], loc);
                });
                out
            }
            Type::Option(e) => {
                let e = (**e).clone();
                let out = self.temp(PY);
                let (some, nothing, end) = (self.new_block(), self.new_block(), self.new_block());
                let is_some = self.is_variant(v, 0);
                self.branch(is_some, some, nothing);
                self.cur = some;
                let inner = self.temp(e);
                self.emit(Inst::EnumPayload {
                    dst: inner,
                    src: v,
                    variant: 0,
                    index: 0,
                });
                let object = self.make_object(inner, loc);
                self.emit(Inst::Copy {
                    dst: out,
                    src: object,
                });
                self.jump_to(end, nothing);
                let object = self.py("none", PY, vec![], loc);
                self.emit(Inst::Copy {
                    dst: out,
                    src: object,
                });
                self.jump_to(end, end);
                out
            }
            Type::Struct(name) => {
                let name = self.text(name);
                self.py("from_struct", PY, vec![v, name], loc)
            }
            _ => v, // the checker lets nothing else through
        }
    }

    /// `int(x)`, `str(x)` ...
    pub(super) fn convert_object(&mut self, v: LocalId, ty: &Type, loc: Span) -> LocalId {
        self.of_object(v, ty, loc)
    }

    /// The object `v` as a value of type `ty`.
    pub(super) fn of_object(&mut self, v: LocalId, ty: &Type, loc: Span) -> LocalId {
        if let Some(label) = self.label {
            return self.of_argument(v, ty, label, loc);
        }
        match ty {
            Type::Prim(p) => match p {
                Prim::Py => v,
                Prim::None => self.konst(NONE, Const::None),
                Prim::Bool => self.py("truth", BOOL, vec![v], loc),
                Prim::Str => self.py("to_str", STR, vec![v], loc),
                Prim::U64 => self.py("to_uint", U64, vec![v], loc),
                Prim::I64 => self.py("to_int", I64, vec![v], loc),
                Prim::F64 => self.py("to_float", F64, vec![v], loc),
                p => {
                    let wide = if p.is_float() { F64 } else { I64 };
                    let v = self.of_object(v, &wide, loc);
                    let dst = self.temp(ty.clone());
                    self.emit(Inst::Convert {
                        dst,
                        src: v,
                        name: p.name().to_string(),
                        loc,
                    });
                    dst
                }
            },
            _ => self.items_of(v, ty, loc),
        }
    }

    /// A list, a dict or an option, part by part.
    fn items_of(&mut self, v: LocalId, ty: &Type, loc: Span) -> LocalId {
        match ty {
            Type::List(e) => {
                let list = self.temp(ty.clone());
                self.emit(Inst::NewList {
                    dst: list,
                    elems: vec![],
                });
                self.each_object(v, loc, |f, item| {
                    let value = f.of_object(item, e, loc);
                    f.emit(Inst::ListAppend { list, value });
                });
                list
            }
            Type::Dict(k, value) => {
                let map = self.temp(ty.clone());
                self.emit(Inst::NewMap { dst: map });
                self.each_object(v, loc, |f, key| {
                    let item = f.py("item", PY, vec![v, key], loc);
                    let key = f.of_object(key, k, loc);
                    let value = f.of_object(item, value, loc);
                    f.emit(Inst::MapSet { map, key, value });
                });
                map
            }
            Type::Option(e) => {
                let out = self.temp(ty.clone());
                let (some, nothing, end) = (self.new_block(), self.new_block(), self.new_block());
                let is_none = self.py("is_none", BOOL, vec![v], loc);
                self.branch(is_none, nothing, some);
                self.cur = some;
                let inner = self.of_object(v, e, loc);
                self.emit(Inst::NewEnum {
                    dst: out,
                    variant: 0,
                    payload: vec![inner],
                });
                self.jump_to(end, nothing);
                self.emit(Inst::NewEnum {
                    dst: out,
                    variant: 1,
                    payload: vec![],
                });
                self.jump_to(end, end);
                out
            }
            _ => self.temp(ty.clone()),
        }
    }

    /// The same for an argument of an exported function: only what is meant for it. `int("3")` is fine where somebody writes it,
    /// and "3" for a number is a mistake.
    fn of_argument(&mut self, v: LocalId, ty: &Type, label: LocalId, loc: Span) -> LocalId {
        match ty {
            Type::Prim(p) => {
                let (op, wide) = match p {
                    Prim::Py => return v,
                    Prim::Bool => return self.py("arg_bool", BOOL, vec![v, label], loc),
                    Prim::Str => return self.py("arg_str", STR, vec![v, label], loc),
                    p if p.is_float() => ("arg_float", F64),
                    Prim::U8 | Prim::U16 | Prim::U32 | Prim::U64 => ("arg_uint", U64),
                    _ => ("arg_int", I64),
                };
                let mut args = vec![v, label];
                if !p.is_float() {
                    let bits = match p {
                        Prim::I8 | Prim::U8 => 8,
                        Prim::I16 | Prim::U16 => 16,
                        Prim::I32 | Prim::U32 => 32,
                        _ => 64,
                    };
                    args.push(self.konst(I64, Const::Int(bits)));
                }
                let v = self.py(op, wide, args, loc);
                self.widened(v, ty.clone(), loc)
            }
            Type::Tensor { .. } => self.py("arg_tensor", ty.clone(), vec![v, label], loc),
            Type::Struct(name) => {
                let name = self.text(name);
                self.py("arg_struct", ty.clone(), vec![v, label, name], loc)
            }
            Type::List(_) | Type::Dict(..) => {
                // A text would go through a loop too, letter by letter.
                let what = self.text(&ty.to_string());
                let v = self.py("arg_items", PY, vec![v, label, what], loc);
                self.items_of(v, ty, loc)
            }
            Type::Option(_) => self.items_of(v, ty, loc),
            _ => self.temp(ty.clone()),
        }
    }

    pub(super) fn widened(&mut self, v: LocalId, to: Type, loc: Span) -> LocalId {
        if self.local_ty(v) == to {
            return v;
        }
        let name = to.to_string();
        let dst = self.temp(to);
        self.emit(Inst::Convert {
            dst,
            src: v,
            name,
            loc,
        });
        dst
    }

    fn is_variant(&mut self, v: LocalId, variant: i128) -> LocalId {
        let tag = self.temp(I64);
        self.emit(Inst::EnumTag { dst: tag, src: v });
        let want = self.konst(I64, Const::Int(variant));
        let dst = self.temp(BOOL);
        self.emit(Inst::Binary {
            dst,
            op: BinOp::Eq,
            lhs: tag,
            rhs: want,
            loc: Span::default(),
        });
        dst
    }

    /// The keys, the values or the items of a dict or a set, as a list.
    fn parts(&mut self, map: LocalId, method: &str, of: &Type) -> LocalId {
        let dst = self.temp(Type::list(of.clone()));
        self.emit(Inst::MapMethod {
            dst,
            method: method.to_string(),
            map,
            args: vec![],
        });
        dst
    }

    /// Run `body` for every item of a list: of a copy, because Python can change the list meanwhile. (Vizier takes the copy out where that
    /// cannot be.)
    fn each(&mut self, list: LocalId, elem: &Type, body: impl FnOnce(&mut Self, LocalId)) {
        let no_loc = Span::default();
        let copy = self.temp(self.local_ty(list));
        self.emit(Inst::ListCopy { dst: copy, list });
        let list = copy;
        self.py("hold", NONE, vec![], no_loc);
        self.tries.holds += 1;
        let n = self.temp(I64);
        self.emit(Inst::Builtin {
            dst: Some(n),
            which: Builtin::Len,
            args: vec![list],
            loc: no_loc,
        });
        self.scopes.push(HashMap::new());
        let i = self.var("k", I64);
        self.emit(Inst::Const {
            dst: i,
            value: Const::Int(0),
        });
        let one = self.konst(I64, Const::Int(1));
        let (header, inside, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.jump_to(header, header);
        let go = self.temp(BOOL);
        self.emit(Inst::Binary {
            dst: go,
            op: BinOp::Lt,
            lhs: i,
            rhs: n,
            loc: no_loc,
        });
        self.branch(go, inside, exit);
        self.cur = inside;
        let item = self.temp(elem.clone());
        self.emit(Inst::ListGetUnchecked {
            dst: item,
            list,
            index: i,
            buffer: None,
        });
        body(self, item);
        self.emit(Inst::Binary {
            dst: i,
            op: BinOp::Add,
            lhs: i,
            rhs: one,
            loc: no_loc,
        });
        self.jump_to(header, exit);
        self.scopes.pop();
        self.tries.holds -= 1;
        self.py("let_go", NONE, vec![], no_loc);
    }

    /// Run `body` for everything that an object gives in a loop, for conversions.
    fn each_object(&mut self, v: LocalId, loc: Span, body: impl FnOnce(&mut Self, LocalId)) {
        self.py("hold", NONE, vec![], loc);
        self.tries.holds += 1;
        let iterator = self.py("iter", PY, vec![v], loc);
        let (header, inside, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.jump_to(header, header);
        let item = self.py("next", PY, vec![iterator], loc);
        let go = self.py("there", BOOL, vec![item], loc);
        self.branch(go, inside, exit);
        self.cur = inside;
        body(self, item);
        self.jump_to(header, exit);
        self.tries.holds -= 1;
        self.py("let_go", NONE, vec![], loc);
    }

    /// `for x in object:`
    pub(super) fn for_object(&mut self, var: &'a str, v: LocalId, body: &'a [Stmt], loc: Span) {
        let iterator = self.py("iter", PY, vec![v], loc);
        let (header, inside, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.jump_to(header, header);
        let item = self.py("next", PY, vec![iterator], loc);
        let go = self.py("there", BOOL, vec![item], loc);
        self.branch(go, inside, exit);
        self.cur = inside;
        self.scopes.push(HashMap::new());
        let x = self.var(var, PY);
        self.emit(Inst::Copy { dst: x, src: item });
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: header,
            withs: self.withs.len(),
            tries: self.tries.handlers.len(),
        });
        self.stmts(body);
        self.loops.pop();
        self.scopes.pop();
        self.jump_to(header, exit);
    }

    pub(super) fn py_binary(&mut self, op: BinOp, l: LocalId, r: LocalId, loc: Span) -> LocalId {
        let (l, r) = (self.make_object(l, loc), self.make_object(r, loc));
        self.py(operation(op), PY, vec![l, r], loc)
    }

    /// `x op= y`: lists and arrays change themselves.
    fn py_inplace(&mut self, op: BinOp, x: LocalId, y: LocalId, loc: Span) -> LocalId {
        let y = self.make_object(y, loc);
        let op = match op {
            BinOp::Add => "in_add",
            BinOp::Sub => "in_sub",
            BinOp::Mul => "in_mul",
            BinOp::Div => "in_div",
            BinOp::FloorDiv => "in_floordiv",
            BinOp::Mod => "in_mod",
            BinOp::Pow => "in_pow",
            other => return self.py_binary(other, x, y, loc),
        };
        self.py(op, PY, vec![x, y], loc)
    }

    /// `object[index]`; with a value: `object[index] = value`.
    pub(super) fn py_index(&mut self, object: LocalId, index: &'a Expr) -> LocalId {
        let i = self.py_arg(index);
        self.py("item", PY, vec![object, i], index.span)
    }

    pub(super) fn py_set_index(&mut self, object: LocalId, index: &'a Expr, value: LocalId) {
        let i = self.py_arg(index);
        let value = self.make_object(value, index.span);
        self.py("set_item", NONE, vec![object, i, value], index.span);
    }

    pub(super) fn py_attribute(&mut self, object: LocalId, name: &str, loc: Span) -> LocalId {
        let name = self.text(name);
        self.py("attr", PY, vec![object, name], loc)
    }

    pub(super) fn py_set_attribute(&mut self, object: LocalId, name: &str, v: LocalId, loc: Span) {
        let name = self.text(name);
        let v = self.make_object(v, loc);
        self.py("set_attr", NONE, vec![object, name, v], loc);
    }

    /// `x op= v` for an object, or for a part of one.
    pub(super) fn py_update(&mut self, span: Span, op: BinOp, target: &'a Expr, v: LocalId) {
        match &target.kind {
            ExprKind::Name(_) => {
                let cur = self.expr(target);
                let src = self.py_inplace(op, cur, v, span);
                self.emit(Inst::Copy { dst: cur, src });
            }
            ExprKind::Index { obj, index } => {
                let object = self.expr(obj);
                let i = self.py_arg(index);
                let cur = self.py("item", PY, vec![object, i], index.span);
                let r = self.py_inplace(op, cur, v, span);
                self.py("set_item", NONE, vec![object, i, r], index.span);
            }
            ExprKind::Attribute { obj, name, .. } => {
                let object = self.expr(obj);
                let cur = self.py_attribute(object, name, target.span);
                let r = self.py_inplace(op, cur, v, span);
                self.py_set_attribute(object, name, r, target.span);
            }
            _ => {}
        }
    }

    /// Everything that the checker calls `CallKind::Python`.
    pub(super) fn python(
        &mut self,
        e: &'a Expr,
        func: &'a Expr,
        args: &'a [Arg],
        op: &'static str,
    ) -> LocalId {
        let ty = self.ty(e);
        match op {
            "call" => {
                let f = match &func.kind {
                    ExprKind::Attribute { obj, name, .. } => {
                        let object = self.expr(obj);
                        self.py_attribute(object, name, func.span)
                    }
                    _ => self.expr(func),
                };
                self.py_call("call", f, args, e.span)
            }
            "attempt" => {
                let f = self.expr(&args[0].value);
                let result = self.py_call("try_call", f, &args[1..], e.span);
                let out = self.temp(ty.clone());
                let (good, bad, end) = (self.new_block(), self.new_block(), self.new_block());
                let failed = self.py("failed", BOOL, vec![result], e.span);
                self.branch(failed, bad, good);
                self.cur = good;
                self.emit(Inst::NewEnum {
                    dst: out,
                    variant: 0,
                    payload: vec![result],
                });
                self.jump_to(end, bad);
                let error = self.described(result, e.span);
                self.emit(Inst::NewEnum {
                    dst: out,
                    variant: 1,
                    payload: vec![error],
                });
                self.jump_to(end, end);
                out
            }
            "fields" => {
                let value = self.expr(&args[0].value);
                let dict = self.py("new_dict", PY, vec![], e.span);
                let info = match self.local_ty(value) {
                    Type::Struct(name) => self.sh.checked.struct_info(&name),
                    _ => None,
                };
                let fields = info.map_or(vec![], |s| s.fields.clone());
                for (i, (name, ty)) in fields.into_iter().enumerate() {
                    let dst = self.temp(erase(&ty));
                    self.emit(Inst::GetField {
                        dst,
                        obj: value,
                        field: i,
                    });
                    let item = self.make_object(dst, e.span);
                    let name = self.text(&name);
                    let name = self.make_object(name, e.span);
                    self.py("set_item", NONE, vec![dict, name, item], e.span);
                }
                dict
            }
            "convert" => {
                let v = self.expr(&args[0].value);
                self.of_object(v, &ty, e.span)
            }
            "from_numpy" | "from_torch" => {
                let v = self.expr(&args[0].value);
                self.py(op, ty, vec![v], e.span)
            }
            _ => {
                // t.numpy(), t.torch()
                let ExprKind::Attribute { obj, .. } = &func.kind else {
                    return self.temp(ty);
                };
                let t = self.expr(obj);
                self.py(op, PY, vec![t], e.span)
            }
        }
    }

    fn py_call(&mut self, op: &'static str, f: LocalId, args: &'a [Arg], loc: Span) -> LocalId {
        let names: Vec<&str> = args.iter().filter_map(|a| a.name.as_deref()).collect();
        let names = self.text(&names.join(","));
        let mut all = vec![f, names];
        for a in args {
            all.push(self.py_arg(&a.value));
        }
        self.py(op, PY, all, loc)
    }

    /// A call with arguments that are there already.
    pub(super) fn py_call_with(
        &mut self,
        op: &'static str,
        f: LocalId,
        args: Vec<LocalId>,
        loc: Span,
    ) -> LocalId {
        let names = self.text("");
        self.py(op, PY, [vec![f, names], args].concat(), loc)
    }

    /// A function that Python can call: it takes the tuple of the arguments and gives an object.
    fn callback(&mut self, name: &str) -> FuncId {
        let key = format!("__callback_{name}");
        if let Some(id) = self.sh.callbacks.borrow().get(&key) {
            return *id;
        }
        let Some(sig) = self.sh.checked.func(name).cloned() else {
            return 0;
        };
        // An argument that cannot be converted: the place is the function.
        let of_name = |i: &Item| match i {
            Item::Func(f) if f.name == name => Some(f.name_span),
            _ => None,
        };
        let loc = self.sh.items.iter().find_map(of_name).unwrap_or_default();
        if self.sh.is_module {
            let func = self.sh.func_ids.get(name).copied().unwrap_or(0);
            let names: Vec<String> = (1..=sig.params.len()).map(|i| i.to_string()).collect();
            let (f, args) =
                super::exports::wrapper(self.sh, name, func, &names, &sig.params, &sig.ret, loc);
            let mut extra = self.sh.extra.borrow_mut();
            let id = (self.sh.func_ids.len() + extra.len()) as FuncId;
            extra.push(f.into_func(&key, vec![args], PY, loc));
            self.sh.callbacks.borrow_mut().insert(key, id);
            return id;
        }
        let mut f = FnLower::new(self.sh);
        f.tries.raises = self.sh.checked.in_try.contains(name).then_some(PY);
        let tuple = f.temp(PY);
        let args = sig
            .params
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let i = f.konst(I64, Const::Int(i as i128));
                let i = f.py("from_int", PY, vec![i], loc);
                let item = f.py("item", PY, vec![tuple, i], loc);
                f.of_object(item, &erase(t), loc)
            })
            .collect();
        let dst = f.temp(erase(&sig.ret));
        f.emit(Inst::Call {
            dst: Some(dst),
            func: self.sh.func_ids.get(name).copied().unwrap_or(0),
            args,
            loc,
        });
        let result = f.make_object(dst, loc);
        f.terminate(Term::Return(Some(result)));
        let mut extra = self.sh.extra.borrow_mut();
        let id = (self.sh.func_ids.len() + extra.len()) as FuncId;
        extra.push(f.into_func(&key, vec![tuple], PY, loc));
        self.sh.callbacks.borrow_mut().insert(key, id);
        id
    }
}
