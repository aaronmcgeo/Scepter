//! `@export`: what Python sees of a module (DQ-77, docs/python-modules.md).

use scepter_syntax::ast::Decorator;

use super::*;

/// What can go through, for messages.
const CAN: &str =
    "numbers, bool, str, tensors, lists, dicts, Option and structs with `@export` can go through";

impl<'m> Checker<'m> {
    /// Is there something for Python, or a test, in the main file?
    pub(super) fn has_exports(&self) -> bool {
        // Names of other modules have a point in them. Tests do not need a `main` either.
        let func = |f: &Sig| !f.node.decorators.is_empty() && !f.node.name.contains('.');
        let st = |s: &SInfo| s.node.is_exported() && !s.node.name.contains('.');
        self.funcs.values().any(func) || self.structs.values().any(st)
    }

    /// The structs that Python knows.
    fn is_class(&self, name: &str) -> bool {
        self.structs
            .get(name)
            .is_some_and(|s| s.node.is_exported() && !name.contains('.'))
    }

    /// Can Python get (`out`) or give a value of this type?
    fn crosses(&self, t: &Type, out: bool) -> bool {
        match t {
            Type::Prim(Prim::None) => out,
            Type::Prim(p) => *p != Prim::Packed,
            Type::List(e) => self.crosses(e, out),
            Type::Dict(k, v) => self.crosses(k, out) && self.crosses(v, out),
            Type::Option(e) => !matches!(**e, Type::Option(_)) && self.crosses(e, out),
            Type::Set(e) => out && self.crosses(e, out),
            Type::Tensor { dtype, .. } => {
                matches!(dtype, Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64)
            }
            Type::Struct(name) => self.is_class(name),
            _ => false,
        }
    }

    pub(super) fn check_exports(&mut self) {
        for f in self.funcs.values().cloned().collect::<Vec<_>>() {
            self.check_decorators(&f.node.decorators, true);
            if !f.node.is_exported() || f.node.name.contains('.') {
                continue;
            }
            if f.node.name == "main" {
                self.error(
                    "E0310",
                    "`main` is not for Python",
                    f.node.name_span,
                    "it is what `scepter run` starts",
                    "take `@export` away, or give the function another name",
                );
                continue;
            }
            self.check_name(&f.node.name, f.node.name_span);
            self.check_signature(f.node, &f.sig);
        }
        for s in self.structs.values().cloned().collect::<Vec<_>>() {
            self.check_decorators(&s.node.decorators, false);
            if !s.node.is_exported() || s.name.contains('.') {
                continue;
            }
            self.check_name(&s.name, s.node.name_span);
            for field in &s.node.fields {
                let Some(t) = s.fields.get(&field.name) else {
                    continue;
                };
                // Python can give every field when it makes one, and read those without a `_`.
                let both = self.crosses(t, false) && self.crosses(t, true);
                if !both && !t.is_error() {
                    let t = t.clone();
                    let help =
                        format!("{CAN}; without `@export` the struct stays inside of the module");
                    self.error(
                        "E0310",
                        format!("Python cannot have the field `{}`", field.name),
                        field.span,
                        format!("{t} does not go through"),
                        help,
                    );
                }
            }
            for m in s.methods.values().cloned().collect::<Vec<_>>() {
                if !m.node.name.starts_with('_') {
                    self.check_signature(m.node, &m.sig);
                }
            }
        }
    }

    /// Names that a module of Python has already.
    fn check_name(&mut self, name: &str, span: Span) {
        if name == "Error" || name.starts_with("__") {
            self.error(
                "E0310",
                format!("Python cannot have a `{name}` here"),
                span,
                "every module has this name already",
                "take another one",
            );
        }
    }

    fn check_decorators(&mut self, all: &'m [Decorator], of_function: bool) {
        for (i, d) in all.iter().enumerate() {
            let label = match d.name.as_str() {
                n if all[..i].iter().any(|e| e.name == n) => "it is there twice",
                "export" | "generator" if !d.args.is_empty() => "it takes nothing in brackets",
                "property_test" | "generator" if !of_function => "it is for functions",
                "export" | "property_test" | "generator" => continue,
                _ => "there is no such decorator",
            };
            self.error(
                "E0310",
                format!("`@{}` cannot stand here", d.name),
                d.span,
                label,
                "there are `@export` (docs/python-modules.md), `@property_test` and `@generator` (docs/testing.md)",
            );
        }
    }

    fn check_signature(&mut self, node: &'m FuncDef, sig: &FuncSig) {
        let named = node.params.iter().filter(|p| p.ty.is_some());
        let count = named.clone().count();
        // The signature of a method may begin with the struct itself.
        let types = &sig.params[sig.params.len() - count.min(sig.params.len())..];
        let of_params = named.map(|p| p.span).zip(types).map(|(s, t)| (s, t, false));
        let place = node.ret.as_ref().map_or(node.name_span, |r| r.span);
        let bad: Vec<(Span, String)> = of_params
            .chain([(place, &sig.ret, true)])
            .filter(|(_, t, out)| !t.is_error() && !self.crosses(t, *out))
            .map(|(s, t, _)| (s, t.to_string()))
            .collect();
        for (span, t) in bad {
            self.error(
                "E0310",
                format!("Python cannot use `{}`", node.name),
                span,
                format!("{t} does not go through"),
                CAN,
            );
        }
    }
}
