//! Tensors, `grad` and `with orb.step()` in the type checker (docs/tensors.md, docs/grad.md). The
//! shape rules themselves are in `shapes.rs`; this file connects them to expressions, calls and
//! variables.

use super::*;
use crate::shapes::{self, Fit, OpCall, ShapeError, Solver};

/// Tensor variables (by scope and name) and their shapes at one point of a function.
pub(super) type VarShapes = Vec<(usize, String, Vec<Dim>)>;

/// `grad(f, ...)`: a call site, for the check that `f` has a derivative.
pub(super) struct GradSite {
    pub func: String,
    pub span: Span,
}

impl<'m> Checker<'m> {
    pub(super) fn shape_error(&mut self, e: ShapeError, span: Span) -> Type {
        self.error(e.code, e.title, span, e.label, e.help)
    }

    /// `found` where `expected` is needed: does it fit, and is a check at run time needed? Reports
    /// the error when it cannot fit.
    pub(super) fn accept(&mut self, e: &Expr, found: &Type, expected: &Type) -> bool {
        if *expected == PY && *found != PY && self.goes_into_python(found) {
            self.objects.insert(e.id);
            return true;
        }
        match shapes::compatible(found, expected) {
            Fit::Yes => true,
            Fit::AtRunTime => {
                if let Type::Tensor { dims, .. } = expected {
                    self.shape_checks.insert(e.id, dims.clone());
                }
                true
            }
            Fit::No => false,
        }
    }

    /// E0417, E0418 or E0419 for two tensor types that do not fit; None if they are not both tensors.
    pub(super) fn tensor_mismatch(
        &mut self,
        span: Span,
        want: &Type,
        found: &Type,
    ) -> Option<Type> {
        let (Type::Tensor { dtype: a, dims: x }, Type::Tensor { dtype: b, dims: y }) =
            (want, found)
        else {
            return None;
        };
        let (code, title, help) = if a != b {
            (
                "E0419",
                "element types differ",
                format!("convert it with .to_{}()", a.name()),
            )
        } else if x.len() != y.len() {
            ("E0418", "wrong number of dimensions", String::new())
        } else {
            let at = x.iter().zip(y).position(|(p, q)| p != q && *p != Dim::Dyn);
            let help = at.map_or(String::new(), |k| {
                format!("dimension {k} must be {}, found {}", x[k], y[k])
            });
            ("E0417", "tensor shapes do not fit", help)
        };
        Some(self.error(
            code,
            title,
            span,
            format!("expected {want}, found {found}"),
            help,
        ))
    }

    // ---- types ----

    pub(super) fn resolve_tensor(&mut self, r: &TypeRef) -> Type {
        let Some(first) = r.args.first() else {
            return self.error(
                "E0303",
                "`Tensor` needs an element type",
                r.span,
                "for example Tensor[f32, 3, 784]",
                "",
            );
        };
        let packed = matches!(first, TypeArg::Type(t) if t.name == "packed" && t.args.is_empty());
        let item = if packed {
            Type::Prim(Prim::Packed)
        } else {
            self.type_arg(first)
        };
        let dtype = match item {
            Type::Error => return Type::Error,
            Type::Prim(Prim::Packed) => Prim::Packed,
            Type::Prim(p @ (Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64)) => p,
            other => {
                return self.error(
                    "E0303",
                    "a tensor holds f32, f64, i32, i64 or packed",
                    first.span(),
                    format!("found {other}"),
                    "",
                );
            }
        };
        let mut dims = Vec::new();
        for arg in &r.args[1..] {
            dims.push(match arg {
                TypeArg::Int { value, .. } => Dim::Size(*value),
                TypeArg::Any { .. } => Dim::Dyn,
                TypeArg::Rest { name, .. } => Dim::Rest(name.clone()),
                TypeArg::Type(t) if t.args.is_empty() => Dim::Name(t.name.clone()),
                TypeArg::Type(t) => {
                    return self.error(
                        "E0303",
                        "a dimension is a number, a name, `?` or `*Name`",
                        t.span,
                        "",
                        "",
                    );
                }
            });
        }
        if dims.iter().filter(|d| matches!(d, Dim::Rest(_))).count() > 1 {
            return self.error("E0303", "a shape has at most one `*Name`", r.span, "", "");
        }
        Type::Tensor { dtype, dims }
    }

    /// The dimension variables of a function can be used as numbers in its body.
    pub(super) fn declare_dims(&mut self, params: &[Type]) {
        for t in params {
            let Type::Tensor { dims, .. } = t else {
                continue;
            };
            for d in dims {
                if matches!(d, Dim::Rest(_)) {
                    self.dim_names.insert(d.to_string());
                }
                if let Dim::Name(n) = d
                    && !self.scopes[0].contains_key(n)
                    && !self.consts.contains(n)
                {
                    self.scopes[0].insert(n.clone(), I64);
                    self.dim_names.insert(n.clone());
                }
            }
        }
    }

    /// The type written at a variable: a size that is not one of the function's parameters can be any.
    pub(super) fn open_dims(&self, t: &Type) -> Type {
        let known = |d: &Dim| match d {
            Dim::Name(_) | Dim::Rest(_) => self.dim_names.contains(&d.to_string()),
            _ => true,
        };
        shapes::map_dims(t, &|s| {
            if s.iter().any(|d| matches!(d, Dim::Rest(_)) && !known(d)) {
                return shapes::unknown();
            }
            let open = |d: &Dim| if known(d) { d.clone() } else { Dim::Dyn };
            s.iter().map(open).collect()
        })
    }

    // ---- variables: a reassignment may change the shape of a tensor ----

    fn var_mut(&mut self, name: &str) -> Option<&mut Type> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name))
    }

    /// `name = value` for an existing tensor variable. True when it was handled here.
    pub(super) fn reassign_tensor(&mut self, name: &str, old: &Type, value: &'m Expr) -> bool {
        let Type::Tensor { dtype, .. } = old else {
            return false;
        };
        if self.pinned.contains(name) {
            return false;
        }
        let hint = Type::Tensor {
            dtype: *dtype,
            dims: shapes::unknown(),
        };
        let t = self.infer(value, Some(&hint));
        match &t {
            Type::Error => {}
            Type::Tensor { dtype: d, .. } if d == dtype => {
                if let Some(v) = self.var_mut(name) {
                    *v = t.clone();
                }
            }
            _ => self.mismatch(value.span, old, &t),
        }
        true
    }

    pub(super) fn shapes_now(&self) -> VarShapes {
        let mut out = Vec::new();
        for (k, scope) in self.scopes.iter().enumerate() {
            for (n, t) in scope {
                if let Type::Tensor { dims, .. } = t {
                    out.push((k, n.clone(), dims.clone()));
                }
            }
        }
        out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        out
    }

    pub(super) fn set_shapes(&mut self, shapes: &VarShapes) {
        for (k, n, s) in shapes {
            if let Some(Type::Tensor { dims, .. }) = self.scopes[*k].get_mut(n) {
                dims.clone_from(s);
            }
        }
    }

    /// The shapes after two paths of the program meet.
    pub(super) fn join_shapes(a: &VarShapes, b: &VarShapes) -> VarShapes {
        a.iter()
            .zip(b)
            .map(|((k, n, x), (_, _, y))| (*k, n.clone(), shapes::join(x, y)))
            .collect()
    }

    /// The shapes at any place of `body`, which starts with `before` and ends with `after`.
    pub(super) fn shapes_on_the_way(
        &self,
        body: &[Stmt],
        before: &VarShapes,
        after: &VarShapes,
    ) -> VarShapes {
        let once = |name: &String| {
            super::program::times(body, name) == 1
                && body.iter().any(|s| {
                    matches!(&s.kind, StmtKind::Assign { target, .. }
                        if matches!(&target.kind, ExprKind::Name(n) if n == name))
                })
        };
        let mut out = Self::join_shapes(before, after);
        for (_, name, dims) in &mut out {
            // One with a declared shape keeps it.
            let changes = super::program::times(body, name) > 0 && !self.pinned.contains(name);
            if changes && !once(name) {
                *dims = shapes::unknown();
            }
        }
        out
    }

    /// Check a loop. Its body starts with the shapes from before the loop, or those its last
    /// iteration left; when they differ, check again with what both have in common.
    pub(super) fn check_loop(&mut self, body: &mut dyn FnMut(&mut Self)) {
        let mut entry = self.shapes_now();
        let mut breaks = Vec::new();
        // A jump can come from deeper blocks, which have variables of their own.
        let outside = |entry: &VarShapes, all: Vec<VarShapes>| -> Vec<VarShapes> {
            let known =
                |v: &(usize, String, Vec<Dim>)| entry.iter().any(|e| (e.0, &e.1) == (v.0, &v.1));
            all.into_iter()
                .map(|s| s.into_iter().filter(known).collect())
                .collect()
        };
        for round in 0.. {
            let (errors, loops, grads) =
                (self.errors.len(), self.par_loops.len(), self.grads.len());
            self.jumps.push([Vec::new(), Vec::new()]);
            body(self);
            let [left, next] = self.jumps.pop().unwrap_or_default();
            breaks = outside(&entry, left);
            let mut joined = Self::join_shapes(&entry, &self.shapes_now());
            for s in outside(&entry, next) {
                joined = Self::join_shapes(&joined, &s);
            }
            if joined == entry || self.errors.len() > errors {
                break;
            }
            self.par_loops.truncate(loops);
            self.grads.truncate(grads);
            entry = if round == 0 {
                joined
            } else {
                let widen = |((k, n, x), (_, _, y)): (&(usize, String, _), &(usize, String, _))| {
                    let s: Vec<Dim> = if x == y {
                        Vec::clone(x)
                    } else {
                        shapes::unknown()
                    };
                    (*k, n.clone(), s)
                };
                entry.iter().zip(&joined).map(widen).collect()
            };
            self.set_shapes(&entry);
        }
        for s in breaks {
            entry = Self::join_shapes(&entry, &s);
        }
        self.set_shapes(&entry);
    }

    // ---- operators ----

    pub(super) fn tensor_binary(&mut self, e: &'m Expr, op: BinOp, lt: &Type, rt: &Type) -> Type {
        if let Some(t) = [lt, rt].into_iter().find(|t| shapes::is_packed(t)) {
            return self.shape_error(shapes::packed_error(t), e.span);
        }
        let undefined = |c: &mut Self, help: &str| {
            let title = format!("`{}` is not defined for these types", op.symbol());
            c.error("E0407", title, e.span, format!("{lt} and {rt}"), help)
        };
        if op == BinOp::MatMul {
            let (Type::Tensor { dtype: p, dims: a }, Type::Tensor { dtype: q, dims: b }) = (lt, rt)
            else {
                return undefined(self, "`@` needs two tensors");
            };
            if p != q || !p.is_float() {
                return self.error(
                    "E0419",
                    "`@` needs two float tensors of the same type",
                    e.span,
                    format!("{lt} @ {rt}"),
                    "",
                );
            }
            return match shapes::matmul(a, b) {
                Ok(dims) => Type::Tensor { dtype: *p, dims },
                Err(x) => self.shape_error(x, e.span),
            };
        }
        if !matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Pow
        ) && !op.is_comparison()
        {
            return undefined(self, "");
        }
        let (dtype, dims) = match (lt, rt) {
            (Type::Tensor { dtype: p, dims: a }, Type::Tensor { dtype: q, dims: b }) => {
                if p != q {
                    return self.error(
                        "E0419",
                        "element types differ",
                        e.span,
                        format!("{lt} and {rt}"),
                        format!("convert one of them, for example with .to_{}()", p.name()),
                    );
                }
                match shapes::broadcast(a, b) {
                    Ok(s) => (*p, s),
                    Err(x) => return self.shape_error(x, e.span),
                }
            }
            (Type::Tensor { dtype, dims }, x) | (x, Type::Tensor { dtype, dims }) => {
                if !shapes::number_fits(*dtype, x) {
                    return undefined(self, "a tensor goes with tensors and numbers");
                }
                (*dtype, dims.clone())
            }
            _ => return undefined(self, ""),
        };
        if matches!(op, BinOp::Div | BinOp::Pow) && !dtype.is_float() {
            return undefined(self, "convert with .to_f32() first");
        }
        Type::Tensor { dtype, dims }
    }

    // ---- primitives ----

    /// `orb.name(args)` (`receiver` None) or `x.name(args)`.
    pub(super) fn tensor_call(
        &mut self,
        e: &'m Expr,
        name: &str,
        receiver: Option<(&'m Expr, Type)>,
        args: &'m [Arg],
    ) -> Type {
        let mut seen = Vec::new();
        if let Some((_, t)) = &receiver {
            seen.push(shapes::Arg {
                name: None,
                ty: t.clone(),
                literal: None,
                dim: Dim::Dyn,
            });
        }
        for a in args {
            let ty = self.infer(&a.value, None);
            if ty.is_error() {
                for rest in args {
                    if self.types[rest.value.id as usize].is_none() {
                        self.infer(&rest.value, None);
                    }
                }
                return Type::Error;
            }
            let literal = literal_value(&a.value);
            let dim = match (&a.value.kind, literal) {
                (_, Some(v)) if v >= 0 => Dim::Size(v as u128),
                (ExprKind::Name(n), _) if self.dim_names.contains(n) => Dim::Name(n.clone()),
                (ExprKind::List(items), _) => Dim::Size(items.len() as u128),
                _ => Dim::Dyn,
            };
            seen.push(shapes::Arg {
                name: a.name.clone(),
                ty,
                literal,
                dim,
            });
        }
        match shapes::op_call(name, &seen) {
            Ok(OpCall {
                op,
                args,
                ints,
                result,
            }) => {
                let method = receiver.is_some();
                self.calls.insert(
                    e.id,
                    CallKind::Tensor {
                        op,
                        args,
                        ints,
                        method,
                    },
                );
                result
            }
            Err(x) => self.shape_error(x, e.span),
        }
    }

    // ---- calls: solve the dimension variables ----

    /// The parameter and result types of a call, with the callee's dimension variables replaced by
    /// what the arguments say. Reports arguments that cannot fit.
    pub(super) fn call_tensors(&mut self, args: &'m [Arg], params: &[Type], ret: &Type) -> Type {
        let mut solver = Solver::default();
        for (arg, param) in args.iter().zip(params) {
            let Type::Tensor { dtype, dims } = param else {
                if mentions_tensor(param) {
                    let loose = shapes::map_dims(param, &loosen);
                    self.check(&arg.value, &loose);
                } else {
                    self.check(&arg.value, param);
                }
                continue;
            };
            let hint = Type::Tensor {
                dtype: *dtype,
                dims: shapes::unknown(),
            };
            let t = self.infer(&arg.value, Some(&hint));
            match &t {
                Type::Error => {}
                Type::Tensor { dtype: d, dims: s } if d == dtype => {
                    // The function checks what is not known here when it starts.
                    if let Err(x) = solver.unify(dims, s) {
                        self.shape_error(x, arg.value.span);
                    }
                }
                _ => self.mismatch(arg.value.span, param, &t),
            }
        }
        solver.apply_type(ret)
    }

    // ---- models ----

    /// `orb.parameters(m)`, `orb.update(m, grads, opt)`, `orb.save(m, path)` ...
    pub(super) fn model_call(&mut self, e: &'m Expr, op: &'static str, args: &'m [Arg]) -> Type {
        let tensors = Type::list(Type::Tensor {
            dtype: Prim::F32,
            dims: shapes::unknown(),
        });
        let (count, usage, result) = match op {
            "parameters" => (1, "orb.parameters(model)", tensors.clone()),
            "parameter_names" => (1, "orb.parameter_names(model)", Type::list(STR)),
            "set_parameters" => (2, "orb.set_parameters(model, tensors)", NONE),
            "update" => (3, "orb.update(model, gradients, optimizer)", NONE),
            "save" => (2, "orb.save(model, path)", NONE),
            _ => (2, "orb.load(model, path)", NONE),
        };
        let wrong = |c: &mut Self, span: Span, label: String| {
            c.error(
                "E0402",
                format!("wrong arguments for `orb.{op}`"),
                span,
                label,
                usage,
            )
        };
        if args.len() != count {
            self.infer_args(args);
            wrong(self, e.span, format!("{} given", args.len()));
            return result;
        }
        let model = self.infer(&args[0].value, None);
        if model.is_error() {
            self.infer_args(&args[1..]);
            return result;
        }
        if !matches!(model, Type::Struct(_)) {
            self.infer_args(&args[1..]);
            wrong(self, args[0].value.span, format!("{model} is not a struct"));
            return result;
        }
        let mut step = String::new();
        match op {
            "set_parameters" => {
                self.check(&args[1].value, &tensors);
            }
            "save" | "load" => {
                self.check(&args[1].value, &STR);
            }
            "update" => {
                self.check(&args[1].value, &model);
                let opt = self.infer(&args[2].value, None);
                let sig = match &opt {
                    Type::Struct(n) => self
                        .structs
                        .get(n)
                        .and_then(|s| s.methods.get("step"))
                        .map(|m| (m.sig.params.clone(), m.sig.ret.clone())),
                    _ => None,
                };
                let is_list = |t: &Type| matches!(t, Type::List(e) if matches!(&**e, Type::Tensor { dtype: Prim::F32, .. }));
                let fits = sig.is_some_and(|(params, ret)| {
                    params.len() == 2 && params.iter().all(is_list) && is_list(&ret)
                });
                if !fits && !opt.is_error() {
                    let label = format!("{opt} is not an optimizer");
                    let help = "an optimizer has a method `step(self, params: list[Tensor[f32, *S]], \
                                grads: list[Tensor[f32, *S]]) -> list[Tensor[f32, *S]]`";
                    let title = "wrong arguments for `orb.update`";
                    self.error("E0402", title, args[2].value.span, label, help);
                    return result;
                }
                step = format!("{opt}::step");
            }
            _ => {}
        }
        self.calls.insert(e.id, CallKind::Model { op, step });
        result
    }

    // ---- gradients ----

    /// `grad(f)`, `grad(f, wrt=[0, 2])`, `value_and_grad(f)`.
    pub(super) fn grad(&mut self, e: &'m Expr, name: &str, args: &'m [Arg]) -> Type {
        let usage = "grad(f), grad(f, wrt=[0, 2]) or value_and_grad(f)";
        let func = args.first().filter(|a| a.name.is_none());
        let Some(Arg {
            value:
                fe @ Expr {
                    kind: ExprKind::Name(f),
                    ..
                },
            ..
        }) = func
        else {
            for a in args {
                self.infer(&a.value, None);
            }
            return self.error(
                "E0401",
                format!("`{name}` needs the name of a function"),
                e.span,
                "",
                usage,
            );
        };
        let Some(sig) = self
            .funcs
            .get(f)
            .cloned()
            .filter(|_| self.lookup_var(f).is_none())
        else {
            let t = self.infer(fe, None);
            if !t.is_error() {
                self.error(
                    "E0401",
                    format!("`{name}` needs a function"),
                    fe.span,
                    format!("found {t}"),
                    usage,
                );
            }
            return Type::Error;
        };
        self.names.insert(fe.id, NameKind::Func);
        let ft = Type::Func {
            params: sig.sig.params.clone(),
            ret: Box::new(sig.sig.ret.clone()),
        };
        self.set_type(fe, ft);
        let mut wrt = vec![0];
        let mut record = name == "value_and_grad";
        for a in &args[1..] {
            let list = match &a.value.kind {
                ExprKind::List(items) => items.iter().map(literal_value).collect::<Vec<_>>(),
                _ => vec![literal_value(&a.value)],
            };
            self.infer(&a.value, None);
            let ok = a.name.as_deref() == Some("wrt") && !list.is_empty();
            let picked: Option<Vec<usize>> = list
                .iter()
                .map(|v| v.and_then(|v| usize::try_from(v).ok()))
                .collect();
            match picked {
                Some(p) if ok && p.iter().all(|k| *k < sig.sig.params.len()) => {
                    record |= matches!(a.value.kind, ExprKind::List(_));
                    wrt = p;
                }
                _ => {
                    return self.error(
                        "E0402",
                        format!("wrong arguments for `{name}`"),
                        a.span,
                        format!("`{f}` has {} parameters", sig.sig.params.len()),
                        usage,
                    );
                }
            }
        }
        let scalar = match &sig.sig.ret {
            Type::Tensor { dtype, dims } => {
                dtype.is_float()
                    && dims
                        .iter()
                        .all(|d| matches!(d, Dim::Size(1) | Dim::Dyn | Dim::Rest(_)))
            }
            t => t.is_float(),
        };
        if !scalar && !sig.sig.ret.is_error() {
            return self.error(
                "E0421",
                format!("`{f}` does not return one number"),
                fe.span,
                format!("it returns {}", sig.sig.ret),
                "a gradient belongs to one float, or a float tensor with one item: reduce it with \
                 .sum() or .mean()",
            );
        }
        if sig.sig.params.is_empty() {
            return self.error("E0421", format!("`{f}` has no parameters"), fe.span, "", "");
        }
        for k in &wrt {
            let t = &sig.sig.params[*k];
            if !self.has_floats(t, &mut Vec::new()) && !t.is_error() {
                return self.error(
                    "E0421",
                    format!("parameter {k} of `{f}` has no gradient"),
                    fe.span,
                    format!("it is {t}"),
                    "gradients exist for floats, float tensors, and structs and lists of them",
                );
            }
        }
        self.grads.push(GradSite {
            func: f.clone(),
            span: fe.span,
        });
        Type::Grad {
            func: f.clone(),
            wrt,
            record,
            params: sig.sig.params.clone(),
            ret: Box::new(sig.sig.ret.clone()),
        }
    }

    fn has_floats(&self, t: &Type, seen: &mut Vec<String>) -> bool {
        match t {
            Type::Prim(p) => p.is_float(),
            Type::Tensor { dtype, .. } => dtype.is_float(),
            Type::List(e) => self.has_floats(e, seen),
            Type::Struct(n) => {
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                self.structs
                    .get(n)
                    .is_some_and(|s| s.fields.values().any(|f| self.has_floats(f, seen)))
            }
            _ => false,
        }
    }

    /// Calling the result of `grad`: the type of the gradient, or of the record.
    pub(super) fn call_grad(&mut self, e: &'m Expr, args: &'m [Arg], g: &Type) -> Type {
        let Type::Grad {
            func,
            wrt,
            record,
            params,
            ret,
        } = g
        else {
            return Type::Error;
        };
        let value = self.call_signature(e, args, params, ret, &format!("grad({func})"));
        let grads: Vec<Type> = wrt
            .iter()
            .map(|k| {
                let seen = args
                    .get(*k)
                    .and_then(|a| self.types[a.value.id as usize].clone());
                match seen {
                    Some(t @ Type::Tensor { .. }) => t,
                    _ => params[*k].clone(),
                }
            })
            .collect();
        self.calls.insert(
            e.id,
            CallKind::Grad {
                func: func.clone(),
                wrt: wrt.clone(),
                record: *record,
            },
        );
        if !record {
            return grads.into_iter().next().unwrap_or(Type::Error);
        }
        let mut fields = vec![
            ("value".to_string(), value),
            ("grad".to_string(), grads[0].clone()),
        ];
        for (k, t) in wrt.iter().zip(grads) {
            fields.push((format!("g{k}"), t));
        }
        // One record type per combination of field types: shapes are part of them.
        let known = self.records.iter().find(|(_, f)| *f == fields);
        if let Some((name, _)) = known {
            return Type::Struct(name.clone());
        }
        let name = format!("Gradient{}", self.records.len());
        self.records.push((name.clone(), fields));
        Type::Struct(name)
    }

    /// E0420 and E0421 for functions passed to `grad` that have no derivative.
    pub(super) fn check_grads(&mut self) -> Vec<Diagnostic> {
        let sites = std::mem::take(&mut self.grads);
        if sites.is_empty() {
            return vec![];
        }
        let effects = crate::race::effects(&self.race_inputs());
        let mut out = Vec::new();
        for g in sites {
            let (io, global, par) = effects.get(&g.func).copied().unwrap_or_default();
            if global && !io {
                out.push(Diagnostic::new(
                    "E0420",
                    format!("`{}` changes a variable at the top level", g.func),
                    g.span,
                    "a gradient needs a function that only computes",
                    "return the value instead: a function can return a struct of them, and `grad` a part of it",
                ));
            } else if io {
                out.push(Diagnostic::new(
                    "E0420",
                    format!("`{}` does input or output", g.func),
                    g.span,
                    "a gradient needs a function that only computes",
                    "print the value outside, for example `r = value_and_grad(f)(x)` and r.value",
                ));
            } else if par {
                out.push(Diagnostic::new(
                    "E0421",
                    format!("`{}` contains a `par for`", g.func),
                    g.span,
                    "it has no derivative",
                    "use tensor operations, which run on all cores, or a plain `for`",
                ));
            }
        }
        out
    }

    // ---- with ----
}

/// The value of an integer or bool written as a literal.
fn literal_value(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Int { value, .. } => i64::try_from(*value).ok(),
        ExprKind::Bool(b) => Some(i64::from(*b)),
        ExprKind::Unary {
            op: UnOp::Neg,
            operand,
        } => literal_value(operand).map(|v| -v),
        _ => None,
    }
}

/// A shape seen from outside the function or struct whose names it uses.
pub(super) fn loosen(s: &[Dim]) -> Vec<Dim> {
    if s.iter().any(|d| matches!(d, Dim::Rest(_))) {
        return shapes::unknown();
    }
    let open = |d: &Dim| match d {
        Dim::Name(_) => Dim::Dyn,
        d => d.clone(),
    };
    s.iter().map(open).collect()
}

/// The functions of `orb` that take any model.
pub(super) fn model_op(name: &str) -> Option<&'static str> {
    let ops = [
        "parameters",
        "parameter_names",
        "set_parameters",
        "update",
        "save",
        "load",
    ];
    let name = name.strip_prefix("orb.")?;
    ops.into_iter().find(|op| *op == name)
}

pub(super) fn mentions_tensor(t: &Type) -> bool {
    match t {
        Type::Tensor { .. } => true,
        Type::List(e) | Type::Option(e) | Type::Set(e) => mentions_tensor(e),
        Type::Result(a, b) | Type::Dict(a, b) => mentions_tensor(a) || mentions_tensor(b),
        _ => false,
    }
}
