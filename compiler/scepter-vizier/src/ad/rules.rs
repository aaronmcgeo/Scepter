//! The derivative rules: for each instruction of the way forward, what the way back does. `g` is always
//! the adjoint of the instruction's result.

use super::*;

/// The library functions with a rule (`intrinsic_rule`).
pub(super) const INTRINSICS: [&str; 12] = [
    "__exp", "__log", "__log10", "__sin", "__cos", "__tan", "__asin", "__acos", "__atan",
    "__atan2", "__floor", "__ceil",
];

/// Where an instruction stands: its block and its number.
type At = (usize, usize);

fn no_dims(ty: &Type) -> Type {
    scepter_sema::shapes::map_dims(ty, &|_| vec![])
}

/// Do both have the same shape for certain?
fn same_shape(a: &Type, b: &Type) -> bool {
    let unknown = |d: &Dim| matches!(d, Dim::Dyn) || matches!(d, Dim::Rest(n) if n == "?");
    match (a, b) {
        (Type::Tensor { dims: x, .. }, Type::Tensor { dims: y, .. }) => {
            x == y && !x.iter().any(unknown)
        }
        _ => false,
    }
}

impl Ad<'_> {
    // ---- building blocks ----

    pub(super) fn op(
        &mut self,
        op: &'static str,
        ty: &Type,
        args: Vec<LocalId>,
        ints: Vec<i64>,
    ) -> LocalId {
        let dst = self.temp(ty.clone());
        self.emit(tensor(dst, op, args, ints, self.loc));
        dst
    }

    pub(super) fn number(&mut self, v: f64, ty: &Type) -> LocalId {
        let dst = self.temp(ty.clone());
        self.emit(float(dst, v));
        dst
    }

    /// The number `v` as an operand next to values of type `like`.
    pub(super) fn constant(&mut self, v: f64, like: &Type) -> LocalId {
        if is_tensor(like) {
            let x = self.number(v, &F64);
            return self.op("scalar", &no_dims(like), vec![x], vec![]);
        }
        self.number(v, like)
    }

    /// `x op y` on two floats or two tensors. The result has type `ty`.
    pub(super) fn binary(
        &mut self,
        op: &'static str,
        ty: &Type,
        x: LocalId,
        y: LocalId,
    ) -> LocalId {
        if is_tensor(ty) {
            return self.op(op, ty, vec![x, y], vec![]);
        }
        let dst = self.temp(ty.clone());
        let op = match op {
            "add" | "plus" => BinOp::Add,
            "sub" => BinOp::Sub,
            "mul" => BinOp::Mul,
            "div" => BinOp::Div,
            _ => BinOp::Pow,
        };
        self.emit(Inst::Binary {
            dst,
            op,
            lhs: x,
            rhs: y,
            loc: self.loc,
        });
        dst
    }

    fn mul(&mut self, ty: &Type, x: LocalId, y: LocalId) -> LocalId {
        self.binary("mul", ty, x, y)
    }

    fn negative(&mut self, ty: &Type, x: LocalId) -> LocalId {
        if is_tensor(ty) {
            return self.op("neg", ty, vec![x], vec![]);
        }
        let dst = self.temp(ty.clone());
        self.emit(Inst::Unary {
            dst,
            op: UnOp::Neg,
            src: x,
            loc: self.loc,
        });
        dst
    }

    fn compare(&mut self, op: BinOp, x: LocalId, y: LocalId) -> LocalId {
        let dst = self.temp(BOOL);
        self.emit(Inst::Binary {
            dst,
            op,
            lhs: x,
            rhs: y,
            loc: self.loc,
        });
        dst
    }

    /// `x if cond else y`
    fn select(&mut self, cond: LocalId, x: LocalId, y: LocalId, ty: &Type) -> LocalId {
        let dst = self.variable(ty.clone());
        let (yes, no, after) = (self.new_block(), self.new_block(), self.new_block());
        let id = |b: usize| (self.n + b) as u32;
        self.back[self.cur].term = Term::Branch {
            cond,
            then_block: id(yes),
            else_block: id(no),
        };
        for (b, src) in [(yes, x), (no, y)] {
            self.back[b] = Block {
                insts: vec![Inst::Copy { dst, src }],
                term: Term::Jump(id(after)),
                origin: None,
            };
        }
        self.cur = after;
        dst
    }

    /// `g` (of any float type) as a float of the type of `like`.
    fn convert(&mut self, g: LocalId, like: LocalId) -> LocalId {
        let ty = self.ty(like);
        if self.ty(g) == ty {
            return g;
        }
        let dst = self.temp(ty.clone());
        self.emit(Inst::Convert {
            dst,
            src: g,
            name: ty.to_string(),
            loc: self.loc,
        });
        dst
    }

    /// A function of one f64 from the C library, for a float of any type.
    fn libm(&mut self, name: &str, x: LocalId) -> LocalId {
        let wide = self.temp(F64);
        self.emit(Inst::Convert {
            dst: wide,
            src: x,
            name: "f64".to_string(),
            loc: self.loc,
        });
        let r = self.temp(F64);
        self.emit(Inst::Intrinsic {
            dst: r,
            name: name.to_string(),
            args: vec![wide],
        });
        self.convert(r, x)
    }

    /// `t`, a gradient of the shape of `result`, for the operand `x` that may have been stretched to it.
    fn fold(&mut self, t: LocalId, result: LocalId, x: LocalId, (b, i): At) -> LocalId {
        let (have, want) = (self.ty(result), self.ty(x));
        if same_shape(&have, &want) {
            return t;
        }
        let like = self.shape(x, b, i);
        self.op("sum_to", &want, vec![t, like], vec![])
    }

    // ---- the rules ----

    /// Undo instruction `i` of block `b`.
    pub(super) fn reverse(&mut self, inst: &Inst, b: usize, i: usize) -> Res<()> {
        let at = (b, i);
        match inst {
            Inst::Copy { dst, src } if is_value(&self.ty(*dst)) => {
                if let Some((g, maybe)) = self.take(*dst) {
                    self.add(*src, g, maybe);
                }
            }
            Inst::Unary {
                dst,
                op: UnOp::Neg,
                src,
                ..
            } => {
                if let Some((g, _)) = self.take(*dst) {
                    let t = self.negative(&self.ty(*src), g);
                    self.add(*src, t, false);
                }
            }
            Inst::Convert { dst, src, .. } => {
                if let Some((g, _)) = self.take(*dst) {
                    let t = self.convert(g, *src);
                    self.add(*src, t, false);
                }
            }
            Inst::Binary {
                dst,
                op,
                lhs,
                rhs,
                loc,
            } => {
                self.loc = *loc;
                if let Some((g, _)) = self.take(*dst) {
                    let name = match op {
                        BinOp::Add => "add",
                        BinOp::Sub => "sub",
                        BinOp::Mul => "mul",
                        BinOp::Div => "div",
                        BinOp::Pow => "pow",
                        BinOp::Mod => "mod",
                        _ => return Ok(()), // `//` is flat
                    };
                    self.binary_rule(name, g, *dst, *lhs, *rhs, at);
                }
            }
            Inst::Builtin {
                dst: Some(d),
                which,
                args,
                loc,
            } => {
                self.loc = *loc;
                if let Some((g, _)) = self.take(*d) {
                    self.builtin_rule(*which, g, *d, args, at);
                }
            }
            Inst::Intrinsic { dst, name, args } => {
                if let Some((g, _)) = self.take(*dst) {
                    self.intrinsic_rule(name, g, *dst, args, at);
                }
            }
            Inst::Tensor {
                dst: Some(d),
                op,
                args,
                ints,
                loc,
            } => {
                self.loc = *loc;
                self.tensor_rule(*d, op, args, ints, at)?;
            }
            Inst::TensorUpdate {
                dst,
                op: "set",
                args,
                loc,
                ..
            } => {
                self.loc = *loc;
                let Some(g) = self.take_full(*dst, b, i) else {
                    return Ok(());
                };
                let ty = erase(&self.ty(*dst));
                let place = self.save(args[0], b, i);
                if self.is_active(args[1]) {
                    let row = self.op("select", &ty, vec![g, place], vec![0]);
                    let like = self.shape(args[1], b, i);
                    let t = self.op("sum_to", &self.ty(args[1]), vec![row, like], vec![]);
                    self.add(args[1], t, false);
                }
                // The old item had no influence.
                let zero = self.constant(0.0, &ty);
                let rest = self.variable(ty);
                self.emit(Inst::Copy { dst: rest, src: g });
                self.emit(Inst::TensorUpdate {
                    dst: rest,
                    op: "set",
                    args: vec![place, zero],
                    axis: 0,
                    loc: *loc,
                });
                self.add(*dst, rest, false);
            }
            Inst::TensorUpdate {
                op: "add_slice" | "add_item",
                loc,
                ..
            } => {
                let help = "a gradient of a gradient does not go through slices yet";
                return no_derivative("this step", *loc, help);
            }
            Inst::TensorUpdate { dst, args, .. } => {
                if let Some((g, maybe)) = self.take(*dst) {
                    self.add(*dst, g, maybe);
                    self.add(args[0], g, maybe);
                }
            }
            _ => self.object_rule(inst, at),
        }
        Ok(())
    }

    /// Reads and writes of structs and lists: the same on their shadows, the other way round.
    fn object_rule(&mut self, inst: &Inst, (b, i): At) {
        match inst {
            Inst::GetField { dst, obj, field } => {
                if is_value(&self.ty(*dst))
                    && let Some((g, _)) = self.take(*dst)
                {
                    let (obj, field) = (self.save_shadow(*obj, b, i), *field);
                    let ty = erase(&self.ty(*dst));
                    let old = self.temp(ty.clone());
                    self.emit(Inst::GetField {
                        dst: old,
                        obj,
                        field,
                    });
                    let value = self.binary("plus", &ty, old, g);
                    self.emit(Inst::SetField { obj, field, value });
                }
            }
            Inst::ListGet {
                dst, list, index, ..
            }
            | Inst::ListGetUnchecked {
                dst, list, index, ..
            } => {
                if is_value(&self.ty(*dst))
                    && let Some((g, _)) = self.take(*dst)
                {
                    let (list, index) = (self.save_shadow(*list, b, i), self.save(*index, b, i));
                    let ty = erase(&self.ty(*dst));
                    let old = self.temp(ty.clone());
                    self.emit(item(old, list, index));
                    let value = self.binary("plus", &ty, old, g);
                    self.emit(Inst::ListSet {
                        list,
                        index,
                        value,
                        loc: self.loc,
                    });
                }
            }
            Inst::SetField { obj, field, value } if self.is_active(*obj) => {
                let ty = erase(&self.ty(*value));
                let field = *field;
                let read = |dst, obj| Inst::GetField { dst, obj, field };
                let old = self.replaced(&ty, *obj, &read, (b, i));
                let shadow = self.save_shadow(*obj, b, i);
                if is_value(&ty) {
                    let g = self.temp(ty);
                    self.emit(read(g, shadow));
                    self.add(*value, g, false);
                }
                if let Some(value) = old {
                    self.emit(Inst::SetField {
                        obj: shadow,
                        field,
                        value,
                    });
                }
            }
            Inst::ListSet {
                list,
                index,
                value,
                loc,
            } if self.is_active(*list) => {
                self.loc = *loc;
                let ty = erase(&self.ty(*value));
                let read = |dst, list| Inst::ListGet {
                    dst,
                    list,
                    index: *index,
                    loc: *loc,
                };
                let old = self.replaced(&ty, *list, &read, (b, i));
                let (shadow, index) = (self.save_shadow(*list, b, i), self.save(*index, b, i));
                if is_value(&ty) {
                    let g = self.temp(ty);
                    self.emit(item(g, shadow, index));
                    self.add(*value, g, false);
                }
                if let Some(value) = old {
                    self.emit(Inst::ListSet {
                        list: shadow,
                        index,
                        value,
                        loc: *loc,
                    });
                }
            }
            Inst::ListAppend { list, value } if self.is_active(*list) => {
                let shadow = self.save_shadow(*list, b, i);
                let g = self.temp(erase(&self.ty(*value)));
                self.emit(pop(g, shadow, self.loc));
                if is_value(&self.ty(*value)) {
                    self.add(*value, g, false);
                }
            }
            Inst::ListMethod { dst, list, .. }
                if self.is_active(*list) && !self.ty(*dst).is_none() =>
            {
                let list = self.save_shadow(*list, b, i);
                let ty = self.ty(*dst);
                let value = if is_object(&ty) && self.is_active(*dst) {
                    self.save_shadow(*dst, b, i + 1)
                } else if let Some(g) = self.take_full(*dst, b, i) {
                    g
                } else {
                    let like = self.save(*dst, b, i + 1);
                    let mut out = vec![];
                    let z = self.zeros(like, &ty, &mut out);
                    self.back[self.cur].insts.extend(out);
                    z
                };
                self.emit(Inst::ListAppend { list, value });
            }
            Inst::NewStruct { dst, fields, .. } if self.is_active(*dst) => {
                for (field, v) in fields.iter().enumerate() {
                    if self.is_active(*v) && is_value(&self.ty(*v)) {
                        let obj = self.save_shadow(*dst, b, i + 1);
                        let dst = self.temp(erase(&self.ty(*v)));
                        self.emit(Inst::GetField { dst, obj, field });
                        self.add(*v, dst, false);
                    }
                }
            }
            Inst::NewList { dst, elems } if self.is_active(*dst) => {
                for (k, v) in elems.iter().enumerate() {
                    if self.is_active(*v) && is_value(&self.ty(*v)) {
                        let list = self.save_shadow(*dst, b, i + 1);
                        let index = self.temp(I64);
                        self.emit(int(index, k as i128));
                        let g = self.temp(erase(&self.ty(*v)));
                        self.emit(item(g, list, index));
                        self.add(*v, g, false);
                    }
                }
            }
            Inst::ListCopy { dst, list } if self.is_active(*dst) => {
                let ty = self.ty(*dst);
                if matches!(&ty, Type::List(e) if is_value(e)) {
                    let to = self.save_shadow(*list, b, i);
                    let from = self.save_shadow(*dst, b, i + 1);
                    let func = self.add_fn(&ty);
                    self.emit(Inst::Call {
                        dst: None,
                        func,
                        args: vec![to, from],
                        loc: self.loc,
                    });
                }
            }
            _ => {}
        }
    }

    /// What the shadow cell that a store overwrites must hold again on the way back: the shadow object
    /// that was there, or zeros of the old value's shape. `read(dst, obj)` reads the cell of an object.
    fn replaced(
        &mut self,
        ty: &Type,
        obj: LocalId,
        read: &dyn Fn(LocalId, LocalId) -> Inst,
        (b, i): At,
    ) -> Option<LocalId> {
        if let Type::Prim(p) = ty {
            return p.is_float().then(|| self.number(0.0, ty));
        }
        if !has_floats(ty, self.p, &mut vec![]) {
            return None;
        }
        let once = !self.looped[b];
        let old = self.temp(ty.clone());
        if is_object(ty) {
            let shadow = self.shadow_of(obj);
            self.pre[b][i].push(read(old, shadow));
            return Some(self.keep(old, (old, 0, false), once, b, i));
        }
        let z = self.temp(ty.clone());
        self.pre[b][i].push(read(old, obj));
        self.pre[b][i].push(tensor(z, "zeros_like", vec![old], vec![], self.loc));
        Some(self.keep(z, (z, 0, false), once, b, i))
    }

    /// `d = x op y` on floats or on tensors.
    fn binary_rule(&mut self, op: &str, g: LocalId, d: LocalId, x: LocalId, y: LocalId, at: At) {
        let (b, i) = at;
        let ty = &self.ty(d);
        let (ax, ay) = (self.is_active(x), self.is_active(y));
        let (mut gx, mut gy) = (None, None);
        match op {
            "add" | "plus" => (gx, gy) = (Some(g), Some(g)),
            "mod" => gx = Some(g),
            "sub" => {
                gx = Some(g);
                gy = ay.then(|| self.negative(ty, g));
            }
            "mul" => {
                if ax {
                    let v = self.save_light(y, b, i);
                    gx = Some(self.mul(ty, g, v));
                }
                if ay {
                    let v = self.save_light(x, b, i);
                    gy = Some(self.mul(ty, g, v));
                }
            }
            "div" => {
                let v = self.save_light(y, b, i);
                let q = self.binary("div", ty, g, v);
                gx = Some(q);
                if ay {
                    let r = self.save_light(d, b, i + 1);
                    let t = self.mul(ty, q, r);
                    gy = Some(self.negative(ty, t));
                }
            }
            "pow" => {
                if ax {
                    let (u, v) = (self.save_light(x, b, i), self.save_light(y, b, i));
                    let yt = self.ty(y);
                    let one = self.constant(1.0, &yt);
                    let less = self.binary("sub", &yt, v, one);
                    let p = self.binary("pow", ty, u, less);
                    let t = self.mul(ty, g, v);
                    gx = Some(self.mul(ty, t, p));
                }
                if ay {
                    let (u, r) = (self.save_light(x, b, i), self.save_light(d, b, i + 1));
                    let l = if is_tensor(ty) {
                        self.op("log", &self.ty(x), vec![u], vec![])
                    } else {
                        self.libm("__log", u)
                    };
                    let t = self.mul(ty, g, r);
                    gy = Some(self.mul(ty, t, l));
                }
            }
            "maximum" | "minimum" => {
                let (u, v) = (self.save_light(x, b, i), self.save_light(y, b, i));
                let wins = if op == "maximum" { "gt" } else { "lt" };
                // Where both are equal they share the gradient, as in PyTorch; next to a number (`relu`)
                // it is zero.
                let half = (ax && ay).then(|| {
                    let same = self.op("eq", ty, vec![u, v], vec![]);
                    let h = self.constant(0.5, ty);
                    self.mul(ty, same, h)
                });
                let mut part = |a, c| {
                    let mut m = self.op(wins, ty, vec![a, c], vec![]);
                    if let Some(h) = half {
                        m = self.binary("add", ty, m, h);
                    }
                    self.mul(ty, g, m)
                };
                gx = ax.then(|| part(u, v));
                gy = ay.then(|| part(v, u));
            }
            _ => {}
        }
        for (on, t, to) in [(ax, gx, x), (ay, gy, y)] {
            if let Some(mut t) = t.filter(|_| on) {
                if is_tensor(ty) {
                    t = self.fold(t, d, to, at);
                }
                self.add(to, t, false);
            }
        }
    }

    fn builtin_rule(&mut self, which: Builtin, g: LocalId, d: LocalId, args: &[LocalId], at: At) {
        let (b, i) = at;
        let ty = &self.ty(d);
        match which {
            Builtin::Abs => {
                let x = self.save(args[0], b, i);
                let zero = self.number(0.0, ty);
                let minus = self.negative(ty, g);
                let below = self.compare(BinOp::Lt, x, zero);
                let t = self.select(below, minus, g, ty);
                self.add(args[0], t, false);
            }
            Builtin::Sqrt => {
                let r = self.save(d, b, i + 1);
                let two = self.number(2.0, ty);
                let twice = self.mul(ty, two, r);
                let t = self.binary("div", ty, g, twice);
                self.add(args[0], t, false);
            }
            Builtin::Min | Builtin::Max => {
                let (x, y) = (self.save(args[0], b, i), self.save(args[1], b, i));
                let op = if which == Builtin::Min {
                    BinOp::Lt
                } else {
                    BinOp::Gt
                };
                let second = self.compare(op, y, x); // the same test as the builtin
                let zero = self.number(0.0, ty);
                let gx = self.select(second, zero, g, ty);
                let gy = self.select(second, g, zero, ty);
                self.add(args[0], gx, false);
                self.add(args[1], gy, false);
            }
            _ => {}
        }
    }

    fn intrinsic_rule(&mut self, name: &str, g: LocalId, d: LocalId, args: &[LocalId], at: At) {
        let (b, i) = at;
        let ty = &F64;
        let x = self.save(args[0], b, i);
        let t = match name {
            "__exp" => {
                let r = self.save(d, b, i + 1);
                self.mul(ty, g, r)
            }
            "__log" => self.binary("div", ty, g, x),
            "__log10" => {
                let k = self.number(std::f64::consts::LN_10, ty);
                let t = self.mul(ty, x, k);
                self.binary("div", ty, g, t)
            }
            "__sin" => {
                let c = self.libm("__cos", x);
                self.mul(ty, g, c)
            }
            "__cos" => {
                let s = self.libm("__sin", x);
                let t = self.mul(ty, g, s);
                self.negative(ty, t)
            }
            "__tan" | "__atan" => {
                let tan = name == "__tan";
                let v = if tan { self.save(d, b, i + 1) } else { x };
                let one = self.number(1.0, ty);
                let square = self.mul(ty, v, v);
                let k = self.binary("add", ty, one, square);
                self.binary(if tan { "mul" } else { "div" }, ty, g, k)
            }
            "__asin" | "__acos" => {
                let one = self.number(1.0, ty);
                let half = self.number(-0.5, ty);
                let square = self.mul(ty, x, x);
                let k = self.binary("sub", ty, one, square);
                let k = self.binary("pow", ty, k, half);
                let t = self.mul(ty, g, k);
                if name == "__acos" {
                    self.negative(ty, t)
                } else {
                    t
                }
            }
            "__atan2" => {
                // atan2(x, v) here: the first argument is the height.
                let v = self.save(args[1], b, i);
                let (p, q) = (self.mul(ty, x, x), self.mul(ty, v, v));
                let r = self.binary("add", ty, p, q);
                let k = self.binary("div", ty, g, r);
                let t = self.mul(ty, k, x);
                let t = self.negative(ty, t);
                self.add(args[1], t, false);
                self.mul(ty, k, v)
            }
            _ => return, // floor, ceil: flat
        };
        self.add(args[0], t, false);
    }

    fn tensor_rule(
        &mut self,
        d: LocalId,
        op: &'static str,
        args: &[LocalId],
        ints: &[i64],
        at: At,
    ) -> Res<()> {
        let (b, i) = at;
        if FLAT.contains(&op) {
            self.take(d);
            return Ok(());
        }
        // A number computed from a tensor has a number as its adjoint.
        let Some(g) = self.take_full(d, b, i) else {
            return Ok(());
        };
        let ty = &self.ty(d);
        let x = args[0];
        let xt = &self.ty(x);
        let ints_of = || ints.to_vec();
        let t = match op {
            "add" | "sub" | "mul" | "div" | "pow" | "maximum" | "minimum" | "plus" => {
                self.binary_rule(op, g, d, args[0], args[1], at);
                return Ok(());
            }
            "or_zero" => g,
            "neg" => self.negative(ty, g),
            "exp" => {
                let r = self.save_light(d, b, i + 1);
                self.mul(ty, g, r)
            }
            "log" => {
                let v = self.save_light(x, b, i);
                self.binary("div", ty, g, v)
            }
            "sqrt" => {
                let r = self.save_light(d, b, i + 1);
                let half = self.constant(0.5, ty);
                let t = self.mul(ty, g, half);
                self.binary("div", ty, t, r)
            }
            "rsqrt" => {
                let r = self.save_light(d, b, i + 1);
                let three = self.constant(3.0, ty);
                let cube = self.binary("pow", ty, r, three);
                let half = self.constant(-0.5, ty);
                let t = self.mul(ty, g, half);
                self.mul(ty, t, cube)
            }
            "sin" => {
                let v = self.save_light(x, b, i);
                let c = self.op("cos", ty, vec![v], vec![]);
                self.mul(ty, g, c)
            }
            "cos" => {
                let v = self.save_light(x, b, i);
                let s = self.op("sin", ty, vec![v], vec![]);
                let t = self.mul(ty, g, s);
                self.negative(ty, t)
            }
            "tanh" => {
                let r = self.save_light(d, b, i + 1);
                let square = self.mul(ty, r, r);
                let one = self.constant(1.0, ty);
                let k = self.binary("sub", ty, one, square);
                self.mul(ty, g, k)
            }
            "abs" => {
                let v = self.save_light(x, b, i);
                let zero = self.constant(0.0, ty);
                let up = self.op("gt", ty, vec![v, zero], vec![]);
                let down = self.op("lt", ty, vec![v, zero], vec![]);
                let sign = self.binary("sub", ty, up, down);
                self.mul(ty, g, sign)
            }
            "erf" => {
                let v = self.save_light(x, b, i);
                let square = self.mul(ty, v, v);
                let minus = self.negative(ty, square);
                let e = self.op("exp", ty, vec![minus], vec![]);
                let k = self.constant(std::f64::consts::FRAC_2_SQRT_PI, ty);
                let t = self.mul(ty, g, k);
                self.mul(ty, t, e)
            }
            "gelu" => {
                let v = self.save_light(x, b, i);
                let slope = self.op("gelu_slope", ty, vec![v], vec![]);
                self.mul(ty, g, slope)
            }
            // The density of the normal distribution, times 2 - x * x.
            "gelu_slope" => {
                let v = self.save_light(x, b, i);
                let square = self.mul(ty, v, v);
                let half = self.constant(-0.5, ty);
                let h = self.mul(ty, square, half);
                let e = self.op("exp", ty, vec![h], vec![]);
                let k = self.constant(0.398_942_280_401_432_7, ty);
                let density = self.mul(ty, e, k);
                let two = self.constant(2.0, ty);
                let rest = self.binary("sub", ty, two, square);
                let t = self.mul(ty, density, rest);
                self.mul(ty, g, t)
            }
            // x @ weight^T + bias
            "linear" => {
                let (w, bias) = (args[1], args[2]);
                if self.is_active(x) {
                    let (v, like) = (self.save(w, b, i), self.shape(x, b, i));
                    let turned = self.op("transpose", &erase(&self.ty(w)), vec![v], vec![0, 1]);
                    let t = self.op("matmul_back_a", xt, vec![g, turned, like], vec![]);
                    self.add(x, t, false);
                }
                if self.is_active(w) {
                    // g^T @ x, with the rows of the whole batch below each other.
                    let (v, like) = (self.save(x, b, i), self.shape(w, b, i));
                    let t = self.op("matmul_back_b", &self.ty(w), vec![v, g, like], vec![]);
                    self.add(w, t, false);
                }
                if self.is_active(bias) {
                    let like = self.shape(bias, b, i);
                    let t = self.op("sum_to", &self.ty(bias), vec![g, like], vec![]);
                    self.add(bias, t, false);
                }
                return Ok(());
            }
            // One operation computes the gradients of all three; each of them is a part of its result.
            "layer_norm" | "attention" => {
                let v: Vec<LocalId> = match op {
                    "layer_norm" => vec![0, 1, 3],
                    _ => vec![0, 1, 2, 3],
                }
                .into_iter()
                .map(|k| self.save(args[k], b, i))
                .collect();
                let back = if op == "attention" {
                    "attention_back"
                } else {
                    "layer_norm_back"
                };
                let all = [vec![g], v].concat();
                let all = self.op(back, &erase(xt), all, vec![]);
                for (k, a) in args[..3].iter().enumerate() {
                    if self.is_active(*a) {
                        let like = self.shape(*a, b, i);
                        let t = self.op("part", &self.ty(*a), vec![all, like], vec![k as i64]);
                        self.add(*a, t, false);
                    }
                }
                return Ok(());
            }
            // Parts of one tensor, and one tensor of zeros with a part filled in: each undoes the other.
            "part" => {
                let like = self.shape(x, b, i);
                self.op("unpart", xt, vec![g, like], ints_of())
            }
            "unpart" => {
                let like = self.shape(x, b, i);
                self.op("part", xt, vec![g, like], ints_of())
            }
            "layer_norm_back" => {
                self.layer_norm_back_rule(g, args, at);
                return Ok(());
            }
            "where" => {
                let c = self.save_light(args[0], b, i);
                let zero = self.constant(0.0, ty);
                for (k, picked) in [(1, vec![c, g, zero]), (2, vec![c, zero, g])] {
                    if self.is_active(args[k]) {
                        let t = self.op("where", ty, picked, vec![]);
                        let t = self.fold(t, d, args[k], at);
                        self.add(args[k], t, false);
                    }
                }
                return Ok(());
            }
            "cast" => self.op("cast", xt, vec![g], vec![]),
            "sum" | "mean" => {
                let like = self.shape(x, b, i);
                let mut t = self.unreduce(g, ints, xt);
                if op == "mean" {
                    let n = match ints.get(1) {
                        Some(axis) => self.op("size", &I64, vec![like], vec![*axis]),
                        None => self.op("numel", &I64, vec![like], vec![]),
                    };
                    let n = self.op("scalar", &no_dims(xt), vec![n], vec![]);
                    t = self.binary("div", &self.ty(t), t, n);
                }
                self.op("expand_as", xt, vec![t, like], vec![])
            }
            "max" | "min" => {
                // Items that share the first place share the gradient.
                let (v, r) = (self.save(x, b, i), self.save(d, b, i + 1));
                let (t, r) = (self.unreduce(g, ints, xt), self.unreduce(r, ints, xt));
                let hit = self.op("eq", xt, vec![v, r], vec![]);
                let mut keep = ints_of();
                keep[0] = 1;
                let count = self.op("sum", &erase(xt), vec![hit], keep);
                let part = self.binary("div", xt, hit, count);
                self.mul(xt, part, t)
            }
            "matmul" => {
                for (k, back) in [(0, "matmul_back_a"), (1, "matmul_back_b")] {
                    if self.is_active(args[k]) {
                        let other = self.save(args[1 - k], b, i);
                        let like = self.shape(args[k], b, i);
                        let t = self.op(back, &self.ty(args[k]), vec![g, other, like], vec![]);
                        self.add(args[k], t, false);
                    }
                }
                return Ok(());
            }
            "reshape" | "flatten" | "squeeze" | "unsqueeze" | "reshape_as" => {
                let like = self.shape(x, b, i);
                self.op("reshape_as", xt, vec![g, like], vec![])
            }
            "permute" => {
                let n = ints.len() as i64;
                let place = |k: i64| {
                    let here = |a: &i64| (if *a < 0 { a + n } else { *a }) == k;
                    ints.iter().position(here).unwrap_or(0) as i64
                };
                self.op("permute", xt, vec![g], (0..n).map(place).collect())
            }
            "transpose" => self.op("transpose", xt, vec![g], ints_of()),
            "expand" | "expand_as" => {
                let like = self.shape(x, b, i);
                self.op("sum_to", xt, vec![g, like], vec![])
            }
            "sum_to" => {
                let like = self.shape(x, b, i);
                self.op("expand_as", xt, vec![g, like], vec![])
            }
            "slice" | "select" => {
                let (like, from) = (self.shape(x, b, i), self.save(args[1], b, i));
                // Add to one tensor in place: slices often come in groups.
                let sum = self.variable(erase(xt));
                let start = match self.take(x) {
                    Some((t, _)) => Inst::Copy { dst: sum, src: t },
                    None => tensor(sum, "none", vec![], vec![], self.loc),
                };
                self.emit(start);
                self.emit(Inst::TensorUpdate {
                    dst: sum,
                    op: if op == "slice" {
                        "add_slice"
                    } else {
                        "add_item"
                    },
                    args: vec![g, like, from],
                    axis: ints[0],
                    loc: self.loc,
                });
                sum
            }
            "unselect" => {
                let from = self.save(args[2], b, i);
                self.op("select", xt, vec![g, from], ints_of())
            }
            "gather" => {
                let (like, index) = (self.shape(x, b, i), self.save(args[1], b, i));
                let zero = self.op("zeros_like", xt, vec![like], vec![]);
                self.op("scatter_add", xt, vec![zero, index, g], ints_of())
            }
            "scatter_add" => {
                if self.is_active(args[2]) {
                    let index = self.save(args[1], b, i);
                    let like = self.shape(args[2], b, i);
                    let vt = &self.ty(args[2]);
                    let t = self.op("gather", vt, vec![g, index], ints_of());
                    let t = self.op("fit", vt, vec![t, like], vec![]);
                    self.add(args[2], t, false);
                }
                g
            }
            "take" => {
                let (like, index) = (self.shape(x, b, i), self.save(args[1], b, i));
                let zero = self.op("zeros_like", xt, vec![like], vec![]);
                self.op("put_add", xt, vec![zero, index, g], vec![])
            }
            "put_add" => {
                if self.is_active(args[2]) {
                    let index = self.save(args[1], b, i);
                    let like = self.shape(args[2], b, i);
                    let vt = &self.ty(args[2]);
                    let t = self.op("take", vt, vec![g, index], vec![]);
                    let t = self.op("reshape_as", vt, vec![t, like], vec![]);
                    self.add(args[2], t, false);
                }
                g
            }
            "concat" | "stack" => {
                let parts = self.save_shadow(x, b, i);
                self.emit(Inst::Tensor {
                    dst: None,
                    op: "concat_back",
                    args: vec![parts, g],
                    ints: vec![ints[0], i64::from(op == "stack")],
                    loc: self.loc,
                });
                return Ok(());
            }
            "item" => {
                let like = self.shape(x, b, i);
                let t = self.op("scalar", &no_dims(xt), vec![g], vec![]);
                self.op("expand_as", xt, vec![t, like], vec![])
            }
            "scalar" => {
                let number = match ty {
                    Type::Tensor { dtype, .. } => Type::Prim(*dtype),
                    _ => F64,
                };
                let t = self.op("item", &number, vec![g], vec![]);
                self.convert(t, x)
            }
            "to" => {
                let like = self.shape(x, b, i);
                self.op("to_as", xt, vec![g, like], vec![])
            }
            _ => {
                let help = match op {
                    "attend" | "turn" | "project" | "project_normed" | "project_gated" | "rows"
                    | "experts" | "silent" => "it is for using a model, not for training it",
                    _ => "a gradient of a gradient does not go through this operation yet",
                };
                return no_derivative(&format!("the tensor operation `{op}`"), self.loc, help);
            }
        };
        self.add(x, t, false);
        Ok(())
    }

    /// The gradient of `layer_norm_back(g, x, w, eps)`, the way back through a `LayerNorm`, which gives
    /// `[dx, dw, db]`. With z = (x - mean) * s, h = g * w, and u, uw, ub what arrives for its three parts:
    ///
    /// - for g: what the `LayerNorm` does to a small change (u, uw, ub) of its operands, dz * w + z * uw + ub,
    ///   where dz = s * (u - mean(u) - z * mean(z * u));
    /// - for w: the sum of g * dz over the rows;
    /// - for x: s * (q - mean(q) - z * mean(z * q)) for q = g * uw, and from the way s and z depend on x,
    ///   -s * s * (z * (mean(h * u) - mean(h) * mean(u) - H * U) + U * (h - mean(h) - z * H) + H * (u - mean(u) - z * U))
    ///   where H = mean(z * h) and U = mean(z * u).
    ///
    /// Written with plain operations, so that all of this has a gradient again.
    fn layer_norm_back_rule(&mut self, back: LocalId, args: &[LocalId], at: At) {
        let (b, i) = at;
        let ty = &erase(&self.ty(args[1]));
        let [g, x, w] = [0, 1, 2].map(|k| self.save(args[k], b, i));
        let eps = self.save(args[3], b, i);
        let [u, uw, ub] = [(0, x), (1, w), (2, w)]
            .map(|(k, like)| self.op("part", ty, vec![back, like], vec![k]));

        let middle = self.centred(x, ty);
        let square = self.mul(ty, middle, middle);
        let variance = self.row_mean(square, ty);
        let eps = self.op("scalar", &no_dims(ty), vec![eps], vec![]);
        let variance = self.binary("add", ty, variance, eps);
        let s = self.op("rsqrt", ty, vec![variance], vec![]);
        let z = self.mul(ty, middle, s);
        let (h, q) = (self.mul(ty, g, w), self.mul(ty, g, uw));
        // t - mean(t) - z * mean(z * t), and that last mean.
        let rest = |r: &mut Self, t: LocalId| {
            let zt = r.mul(ty, z, t);
            let m = r.row_mean(zt, ty);
            let zm = r.mul(ty, z, m);
            let c = r.centred(t, ty);
            (r.binary("sub", ty, c, zm), m)
        };
        let ((ru, mu), (rh, mh), (rq, _)) = (rest(self, u), rest(self, h), rest(self, q));
        let dz = self.mul(ty, s, ru);

        if self.is_active(args[0]) {
            let (t, more) = (self.mul(ty, dz, w), self.mul(ty, z, uw));
            let t = self.binary("add", ty, t, more);
            let t = self.binary("add", ty, t, ub);
            self.add(args[0], t, false);
        }
        if self.is_active(args[2]) {
            let t = self.mul(ty, g, dz);
            let t = self.op("sum_to", ty, vec![t, w], vec![]);
            self.add(args[2], t, false);
        }
        if self.is_active(args[1]) {
            // mean(h * u) - mean(h) * mean(u) is the mean of the product of the centred ones.
            let (ch, cu) = (self.centred(h, ty), self.centred(u, ty));
            let both = self.mul(ty, ch, cu);
            let both = self.row_mean(both, ty);
            let hu = self.mul(ty, mh, mu);
            let k = self.binary("sub", ty, both, hu);
            let t = self.mul(ty, z, k);
            let (one, two) = (self.mul(ty, rh, mu), self.mul(ty, ru, mh));
            let t = self.binary("add", ty, t, one);
            let t = self.binary("add", ty, t, two);
            let t = self.mul(ty, t, s);
            let t = self.binary("sub", ty, rq, t);
            let t = self.mul(ty, t, s);
            self.add(args[1], t, false);
        }
    }

    /// The mean over the last dimension, which stays with size 1.
    fn row_mean(&mut self, x: LocalId, ty: &Type) -> LocalId {
        self.op("mean", ty, vec![x], vec![1, -1])
    }

    fn centred(&mut self, x: LocalId, ty: &Type) -> LocalId {
        let m = self.row_mean(x, ty);
        self.binary("sub", ty, x, m)
    }

    /// The result of a reduction with its reduced dimension back, of size 1.
    fn unreduce(&mut self, g: LocalId, ints: &[i64], from: &Type) -> LocalId {
        match ints {
            [0, axis] => self.op("unsqueeze", &erase(from), vec![g], vec![*axis]),
            _ => g,
        }
    }
}
