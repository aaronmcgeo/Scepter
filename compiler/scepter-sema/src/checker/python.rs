//! Objects of Python: the type `py` (DQ-76, docs/python.md).
//!
//! What can be done with one is only known when the program runs, so almost everything is allowed and gives another `py`. What goes
//! *into* Python converts by itself; what comes *out* only by a conversion that is written down: `int(x)`, `list[f64](x)`.

use super::*;
use crate::types::PY;

/// The function of the standard library that catches exceptions.
const ATTEMPT: &str = "std.python.attempt";
/// And the one that makes a dict of a struct.
const FIELDS: &str = "std.python.fields";
const PY_ERROR: &str = "std.python.PyError";

/// `int(x)` for the type of x that a program needs, for messages.
pub fn conversion_from_python(wanted: &Type) -> String {
    match wanted {
        Type::Prim(p) if *p != Prim::None && *p != Prim::Py => {
            let name = match p {
                Prim::I64 => "int",
                Prim::F64 => "float",
                p => p.name(),
            };
            format!("convert it: `{name}(x)`")
        }
        Type::List(_) | Type::Dict(..) => format!("convert it: `{wanted}(x)`"),
        Type::Tensor { .. } => {
            "convert it: `orb.from_numpy(x)`, or `orb.from_torch(x)`".to_string()
        }
        _ => String::new(),
    }
}

impl<'m> Checker<'m> {
    /// Can Python get a value of this type?
    pub(super) fn goes_into_python(&self, t: &Type) -> bool {
        match t {
            Type::Prim(p) => *p != Prim::Packed,
            Type::List(e) | Type::Option(e) | Type::Set(e) => self.goes_into_python(e),
            Type::Dict(_, v) => self.goes_into_python(v),
            Type::Tensor { dtype, .. } => {
                matches!(dtype, Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64)
            }
            _ => false,
        }
    }

    /// And can a value of this type be made from an object?
    fn comes_from_python(&self, t: &Type) -> bool {
        match t {
            Type::Prim(p) => *p != Prim::Packed,
            Type::List(e) => self.comes_from_python(e),
            Type::Dict(_, v) => self.comes_from_python(v),
            Type::Option(e) => !matches!(**e, Type::Option(_)) && self.comes_from_python(e),
            _ => false,
        }
    }

    /// Type a value that is given to Python. False: there was an error.
    pub(super) fn python_value(&mut self, e: &'m Expr) -> bool {
        // A function of the program: Python can call it back.
        if let ExprKind::Name(name) = &e.kind
            && self.lookup_var(name).is_none()
            && let Some(sig) = self.funcs.get(name).cloned()
        {
            let (params, ret) = (sig.sig.params, sig.sig.ret);
            let bad = params.iter().find(|t| !self.comes_from_python(t)).cloned();
            let bad = bad.or_else(|| (!self.goes_into_python(&ret)).then(|| ret.clone()));
            if let Some(t) = bad {
                self.error(
                    "E0401",
                    format!("Python cannot call `{name}`"),
                    e.span,
                    format!("{t} does not go through"),
                    "numbers, bool, str, lists, dicts and `py` do",
                );
                return false;
            }
            self.names.insert(e.id, NameKind::Func);
            let ret = Box::new(ret);
            self.set_type(e, Type::Func { params, ret });
            return true;
        }
        if let ExprKind::Slice(parts) = &e.kind {
            self.set_type(e, PY);
            return parts.iter().flatten().all(|p| self.python_value(p));
        }
        // A list for Python may have anything in it, and nothing too.
        if let ExprKind::Tuple(items) | ExprKind::List(items) = &e.kind {
            self.set_type(e, PY);
            return items.iter().all(|p| self.python_value(p));
        }
        let t = self.infer(e, None);
        if t.is_error() {
            return false;
        }
        if !self.goes_into_python(&t) {
            let help = match &t {
                Type::Struct(_) => "`std.python.fields(x)` makes a dict of it",
                _ => "numbers, bool, str, lists, dicts, sets, Option and tensors do",
            };
            self.error(
                "E0401",
                format!("a value of type {t} cannot go into Python"),
                e.span,
                "",
                help,
            );
            return false;
        }
        true
    }

    /// A call of an object, which gives another one.
    pub(super) fn python_call(&mut self, e: &'m Expr, func: &'m Expr, args: &'m [Arg]) -> Type {
        self.set_type(func, PY);
        self.calls.insert(e.id, CallKind::Python("call"));
        let mut named = false;
        for a in args {
            if a.name.is_none() && named {
                self.error(
                    "E0402",
                    "an argument without a name comes after one with a name",
                    a.span,
                    "",
                    "put it in front of them",
                );
            }
            named |= a.name.is_some();
            self.python_value(&a.value);
        }
        PY
    }

    /// Calls that are not calls of an object, but have to do with Python. None: it is something else.
    pub(super) fn python_function(
        &mut self,
        e: &'m Expr,
        func: &'m Expr,
        args: &'m [Arg],
        expected: Option<&Type>,
    ) -> Option<Type> {
        match &func.kind {
            // list[f64](x), dict[str, i64](x)
            ExprKind::Index { obj, .. } => {
                let ExprKind::Name(n) = &obj.kind else {
                    return None;
                };
                if !matches!(n.as_str(), "list" | "dict" | "Option") || self.lookup_var(n).is_some()
                {
                    return None;
                }
                let r = type_in(func)?;
                let t = self.resolve_type(&r);
                if t.is_error() {
                    self.infer_args(args);
                    return Some(t);
                }
                self.calls.insert(e.id, CallKind::Python("convert"));
                self.set_type(func, NONE);
                if self.one_object(e, args, &t.to_string()) && !self.comes_from_python(&t) {
                    return Some(self.error(
                        "E0401",
                        format!("a {t} cannot be made from an object of Python"),
                        func.span,
                        "",
                        "lists and dicts of numbers, bool, str and `py` can",
                    ));
                }
                Some(t)
            }
            ExprKind::Name(n) if self.lookup_var(n).is_none() && !self.funcs.contains(n) => {
                let n = n.as_str();
                match n {
                    "bool" => {
                        self.calls.insert(e.id, CallKind::Python("convert"));
                        self.one_object(e, args, "bool");
                        Some(BOOL)
                    }
                    "orb.from_numpy" | "orb.from_torch" => {
                        let op = if n.ends_with("torch") {
                            "from_torch"
                        } else {
                            "from_numpy"
                        };
                        self.calls.insert(e.id, CallKind::Python(op));
                        self.one_object(e, args, n);
                        // The kind of number comes from where it goes; the sizes are looked at when the program runs.
                        let dtype = match expected {
                            Some(Type::Tensor { dtype, .. }) if *dtype != Prim::Packed => *dtype,
                            _ => Prim::F32,
                        };
                        Some(Type::Tensor {
                            dtype,
                            dims: shapes::unknown(),
                        })
                    }
                    _ => None,
                }
            }
            ExprKind::Name(n) if n == ATTEMPT => {
                self.calls.insert(e.id, CallKind::Python("attempt"));
                let error = Type::Struct(PY_ERROR.to_string());
                match args.split_first() {
                    None => {
                        self.error(
                            "E0402",
                            "`attempt` needs a function of Python",
                            e.span,
                            "nothing given",
                            "for example `attempt(json.loads, text)`",
                        );
                    }
                    Some((f, rest)) => {
                        let t = self.infer(&f.value, None);
                        if t != PY && !t.is_error() {
                            let help = "for example `attempt(json.loads, text)`, without the brackets of `loads`";
                            self.error(
                                "E0401",
                                "`attempt` needs a function of Python",
                                f.span,
                                format!("found {t}"),
                                help,
                            );
                        }
                        for a in rest {
                            self.python_value(&a.value);
                        }
                    }
                }
                Some(Type::result(PY, error))
            }
            ExprKind::Name(n) if n == FIELDS => {
                self.calls.insert(e.id, CallKind::Python("fields"));
                let [a] = args else {
                    self.infer_args(args);
                    return Some(self.error(
                        "E0402",
                        "`fields` takes 1 argument",
                        e.span,
                        format!("{} given", args.len()),
                        "",
                    ));
                };
                let t = self.infer(&a.value, None);
                let fields = match &t {
                    Type::Struct(name) => self.structs.get(name).map(|s| {
                        let of = |n: String| s.fields.get(&n).cloned().map(|t| (n, t));
                        s.fields
                            .keys()
                            .into_iter()
                            .filter_map(of)
                            .collect::<Vec<_>>()
                    }),
                    _ => None,
                };
                let bad = match &fields {
                    _ if t.is_error() => return Some(PY),
                    None => Some(format!("found {t}")),
                    Some(fields) => fields
                        .iter()
                        .find(|(_, t)| !self.goes_into_python(t))
                        .map(|(name, t)| format!("`{name}` is a {t}")),
                };
                if let Some(label) = bad {
                    self.error(
                        "E0401",
                        "`fields` needs a struct whose fields can go into Python",
                        a.span,
                        label,
                        "numbers, bool, str, lists, dicts, sets, Option and tensors can",
                    );
                }
                Some(PY)
            }
            _ => None,
        }
    }

    /// The one argument of a conversion: an object of Python.
    fn one_object(&mut self, e: &'m Expr, args: &'m [Arg], what: &str) -> bool {
        let [a] = args else {
            self.infer_args(args);
            self.error(
                "E0402",
                format!("`{what}` takes 1 argument"),
                e.span,
                format!("{} given", args.len()),
                "",
            );
            return false;
        };
        let t = self.infer(&a.value, None);
        if t.is_error() || t == PY {
            return !t.is_error();
        }
        let help = match (what, &t) {
            ("bool", t) if t.is_numeric() => "compare: `x != 0`",
            ("bool", _) => "compare it with something",
            _ => "",
        };
        self.error(
            "E0401",
            format!("`{what}(...)` converts objects of Python"),
            a.span,
            format!("found {t}"),
            help,
        );
        false
    }

    /// `x + y` where one of them is an object. Comparisons give an object too: for arrays, that is an array.
    pub(super) fn python_binary(&mut self, sides: [(&'m Expr, &Type); 2]) -> Type {
        for (e, t) in sides {
            if !self.goes_into_python(t) {
                return self.error(
                    "E0401",
                    format!("a value of type {t} cannot go into Python"),
                    e.span,
                    "the other side is an object of Python",
                    "",
                );
            }
        }
        PY
    }

    /// `t.numpy()` and `t.torch()`.
    pub(super) fn tensor_to_python(
        &mut self,
        e: &'m Expr,
        name: &str,
        t: &Type,
        args: &'m [Arg],
    ) -> Option<Type> {
        let op = match name {
            "numpy" => "numpy",
            "torch" => "torch",
            _ => return None,
        };
        self.infer_args(args);
        self.calls.insert(e.id, CallKind::Python(op));
        if !args.is_empty() {
            self.error(
                "E0402",
                format!("`{name}` takes 0 arguments"),
                e.span,
                "",
                "",
            );
        } else if !self.goes_into_python(t) {
            self.error(
                "E0419",
                format!("{name}() of a {t}"),
                e.span,
                "NumPy does not know this format",
                "`.dequantize()` makes f32 of it",
            );
        }
        Some(PY)
    }
}

/// The type that is written as an expression: `dict[str, list[f64]]`.
fn type_in(e: &Expr) -> Option<TypeRef> {
    let made = |name: &str, args| TypeRef {
        span: e.span,
        name: name.to_string(),
        args,
    };
    match &e.kind {
        ExprKind::Name(n) => Some(made(n, vec![])),
        ExprKind::Index { obj, index } => {
            let ExprKind::Name(n) = &obj.kind else {
                return None;
            };
            let items = match &index.kind {
                ExprKind::Tuple(items) => items.as_slice(),
                _ => std::slice::from_ref(&**index),
            };
            let args = items.iter().map(|i| type_in(i).map(TypeArg::Type));
            Some(made(n, args.collect::<Option<Vec<_>>>()?))
        }
        _ => None,
    }
}
