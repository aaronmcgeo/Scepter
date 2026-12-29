//! `@property_test` and `@generator` (DQ-79, docs/testing.md).

use scepter_syntax::ast::Decorator;

use super::*;

/// A function that must be true for all values: `scepter test` tries many.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub cases: i64,
    pub seed: i64,
}

fn decorator<'a>(node: &'a FuncDef, name: &str) -> Option<&'a Decorator> {
    node.decorators.iter().find(|d| d.name == name)
}

/// The file it is in: names of imported ones have a point in them.
fn file_of(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(file, _)| file)
}

impl<'m> Checker<'m> {
    pub(super) fn check_properties(&mut self) {
        let mut all: Vec<Sig<'m>> = self.funcs.values().cloned().collect();
        // Those of this file first: they count more than those of imported ones.
        all.sort_by_key(|f| !file_of(&f.node.name).is_empty());
        for f in &all {
            if decorator(f.node, "generator").is_none() {
                continue;
            }
            let ret = f.sig.ret.clone();
            let label = if !f.sig.params.is_empty() {
                "it takes no parameters: it draws what it needs (std.testing)".to_string()
            } else if ret == NONE {
                "it returns nothing".to_string()
            } else if let Some((_, other)) = self.generators.iter().find(|(t, _)| *t == ret) {
                if file_of(other) != file_of(&f.node.name) {
                    continue;
                }
                format!("`{other}` makes values of the type {ret} already")
            } else {
                self.generators.push((ret, f.node.name.clone()));
                continue;
            };
            self.error(
                "E0310",
                "`@generator` cannot stand here",
                f.node.name_span,
                label,
                "it is for a function like `def small() -> Point:`, which makes one value for a test",
            );
        }
        self.find_depths();
        for f in &all {
            // The tests of imported files are run with those files.
            if let Some(d) = decorator(f.node, "property_test")
                && file_of(&f.node.name).is_empty()
            {
                self.check_property(f, d);
            }
        }
    }

    fn check_property(&mut self, f: &Sig<'m>, d: &'m Decorator) {
        let (mut cases, mut seed) = (100, 0);
        for a in &d.args {
            let value = match &a.value.kind {
                ExprKind::Int { value, .. } => i64::try_from(*value).ok(),
                _ => None,
            };
            match (a.name.as_deref(), value) {
                (Some("cases"), Some(v)) if v > 0 => cases = v,
                (Some("seed"), Some(v)) => seed = v,
                _ => {
                    self.error(
                        "E0310",
                        "`@property_test` does not take this",
                        a.span,
                        "",
                        "for example `@property_test(cases=1000, seed=1)`, with whole numbers",
                    );
                }
            }
        }
        if f.sig.ret != BOOL {
            let place = f.node.ret.as_ref().map_or(f.node.name_span, |r| r.span);
            self.error(
                "E0310",
                format!("`{}` cannot be a property test", f.node.name),
                place,
                format!("it returns {}", f.sig.ret),
                "it returns a `bool`: is it true for these values?",
            );
        }
        for (p, t) in f.node.params.iter().zip(&f.sig.params) {
            if t.is_error() {
                continue;
            }
            let drawn = self.can_be_drawn(t, &mut Vec::new());
            if !drawn || self.depth(t).is_none() {
                let label = match drawn {
                    true => format!(
                        "a value of the type {t} never ends: there is always another one in it"
                    ),
                    false => format!("there are no values of the type {t}"),
                };
                self.error(
                    "E0310",
                    format!("`{}` cannot be a property test", f.node.name),
                    p.span,
                    label,
                    "write a function with `@generator` that returns one",
                );
            }
        }
        let names = f.node.params.iter().map(|p| p.name.clone());
        self.properties.push(Property {
            name: f.node.name.clone(),
            params: names.zip(f.sig.params.iter().cloned()).collect(),
            cases,
            seed,
        });
    }

    /// How many values inside of values a simple one of this type has.
    fn depth(&self, t: &Type) -> Option<usize> {
        if self.generators.iter().any(|(g, _)| g == t) {
            return Some(0);
        }
        match t {
            Type::Struct(name) | Type::Enum(name) => self.depths.get(name).copied(),
            Type::Result(a, b) => [a, b].iter().filter_map(|t| self.depth(t)).min(),
            _ => Some(0),
        }
    }

    /// `depths`: those of the simple types first, then those of the types that are made of them, until nothing is new.
    fn find_depths(&mut self) {
        let structs: Vec<(String, Vec<Type>)> = self
            .structs
            .values()
            .map(|s| {
                (
                    s.name.clone(),
                    s.fields.entries.iter().map(|f| f.1.clone()).collect(),
                )
            })
            .collect();
        let enums: Vec<(String, Vec<Vec<Type>>)> = self
            .enums
            .values()
            .map(|e| {
                (
                    e.name.clone(),
                    e.variants.entries.iter().map(|v| v.1.clone()).collect(),
                )
            })
            .collect();
        loop {
            let of = |c: &Self, types: &[Type]| -> Option<usize> {
                let all: Option<Vec<usize>> = types.iter().map(|t| c.depth(t)).collect();
                Some(all?.into_iter().max().unwrap_or(0) + 1)
            };
            let mut new: Vec<(String, usize)> = Vec::new();
            for (name, fields) in &structs {
                new.extend(of(self, fields).map(|d| (name.clone(), d)));
            }
            for (name, variants) in &enums {
                let best = variants.iter().filter_map(|v| of(self, v)).min();
                new.extend(best.map(|d| (name.clone(), d)));
            }
            let before = self.depths.len();
            // The first number that is found is the smallest one.
            for (name, d) in new {
                self.depths.entry(name).or_insert(d);
            }
            if self.depths.len() == before {
                return;
            }
        }
    }

    /// Can a test make values of this type by itself? `inside`: the types that are being looked at.
    fn can_be_drawn(&self, t: &Type, inside: &mut Vec<String>) -> bool {
        if self.generators.iter().any(|(g, _)| g == t) {
            return true;
        }
        match t {
            Type::Prim(p) => !matches!(p, Prim::None | Prim::Py | Prim::Packed),
            Type::List(e) | Type::Option(e) | Type::Set(e) => self.can_be_drawn(e, inside),
            Type::Dict(a, b) | Type::Result(a, b) => {
                self.can_be_drawn(a, inside) && self.can_be_drawn(b, inside)
            }
            Type::Tensor { dtype, .. } => {
                matches!(dtype, Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64)
            }
            Type::Struct(name) | Type::Enum(name) => {
                if inside.contains(name) {
                    return true;
                }
                inside.push(name.clone());
                let good = self
                    .types_inside(name)
                    .iter()
                    .all(|t| self.can_be_drawn(t, inside));
                inside.pop();
                good
            }
            _ => false,
        }
    }
}
