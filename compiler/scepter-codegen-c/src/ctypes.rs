//! C types for Scepter types, and the C literal helpers.
//!
//! | Scepter                | C                                                              |
//! | ---------------------- | -------------------------------------------------------------- |
//! | `i8`..`u64`, `f32`, `f64`, `bool` | `int8_t`..`uint64_t`, `float`, `double`, `bool`     |
//! | `str`                  | `sct_str` (pointer and length, UTF-8, immutable)               |
//! | `None`                 | `sct_none` (a byte that is always 0)                           |
//! | struct `P`             | `sct_s_P *`: a pointer into the arena (so `q = p` aliases)     |
//! | `list[T]`              | `sct_l_<T> *`: a pointer to `{data, len, cap}`                 |
//! | enum `E`               | `sct_e_E`: a tag and a union of payloads, passed by value      |
//! | `Option[T]`, `Result`  | `sct_o_<T>`, `sct_r_<T>_<E>`: the same shape as an enum        |
//!
//! A payload that would contain its own enum (a recursive enum) is stored through a pointer.

use std::collections::HashSet;

use scepter_ir::{Program, erase};
use scepter_sema::{Prim, Type};

/// A variant: its name and the types of its payload.
pub type Variants = Vec<(String, Vec<Type>)>;

pub struct Types<'a> {
    pub program: &'a Program,
    /// Every type that occurs in the program, with the types inside them, each once.
    pub all: Vec<Type>,
    /// Payload slots stored through a pointer: (enum-like type, variant, index).
    boxed: HashSet<(String, usize, usize)>,
}

impl<'a> Types<'a> {
    pub fn new(program: &'a Program) -> Self {
        let mut t = Types {
            program,
            all: Vec::new(),
            boxed: HashSet::new(),
        };
        for s in &program.structs {
            t.add(&Type::Struct(s.name.clone()));
            for (_, ft) in &s.fields {
                t.add(ft);
            }
        }
        for e in &program.enums {
            t.add(&Type::Enum(e.name.clone()));
            for (_, payload) in &e.variants {
                for p in payload {
                    t.add(p);
                }
            }
        }
        for g in &program.globals {
            t.add(&g.ty);
        }
        for f in &program.funcs {
            t.add(&f.ret);
            for l in &f.locals {
                t.add(&l.ty);
            }
        }
        t.compute_boxed();
        t
    }

    /// Add `ty` and the types inside it.
    fn add(&mut self, ty: &Type) {
        let ty = &erase(ty);
        if self.all.contains(ty) {
            return;
        }
        self.all.push(ty.clone());
        match ty {
            Type::List(e) | Type::Option(e) => self.add(e),
            // A dict or set also needs the lists that keys() / values() / items() return, and the
            // Option that get() returns.
            Type::Dict(k, v) => {
                self.add(k);
                self.add(v);
                self.add(&Type::list((**k).clone()));
                self.add(&Type::list((**v).clone()));
                self.add(&Type::option((**v).clone()));
            }
            Type::Set(e) => {
                self.add(e);
                self.add(&Type::list((**e).clone()));
            }
            Type::Result(a, b) => {
                self.add(a);
                self.add(b);
            }
            Type::Enum(_) => {
                if let Some(vs) = self.variants(ty) {
                    for (_, payload) in vs {
                        for p in payload {
                            self.add(&p);
                        }
                    }
                }
            }
            Type::Struct(name) => {
                let fields: Vec<Type> = self
                    .program
                    .structs
                    .iter()
                    .find(|s| &s.name == name)
                    .map(|s| s.fields.iter().map(|(_, t)| t.clone()).collect())
                    .unwrap_or_default();
                for f in fields {
                    self.add(&f);
                }
            }
            _ => {}
        }
    }

    /// The variants of an enum-like type (user enum, `Option`, `Result`), in tag order.
    pub fn variants(&self, ty: &Type) -> Option<Variants> {
        match ty {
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

    pub fn is_enum_like(ty: &Type) -> bool {
        matches!(ty, Type::Enum(_) | Type::Option(_) | Type::Result(..))
    }

    /// The name used inside C identifiers: `i64`, `l_i64`, `s_Particle`, `o_i64`, `r_i64_str`.
    pub fn mangle(ty: &Type) -> String {
        match ty {
            Type::Prim(Prim::None) => "none".to_string(),
            Type::Prim(p) => p.name().to_string(),
            Type::List(e) => format!("l_{}", Self::mangle(e)),
            Type::Dict(k, v) => format!("d_{}_{}", Self::mangle(k), Self::mangle(v)),
            Type::Set(e) => format!("h_{}", Self::mangle(e)),
            Type::Option(e) => format!("o_{}", Self::mangle(e)),
            Type::Result(a, b) => format!("r_{}_{}", Self::mangle(a), Self::mangle(b)),
            Type::Struct(n) => format!("s_{}", c_ident(n)),
            Type::Enum(n) => format!("e_{}", c_ident(n)),
            Type::Vec(t, n) => format!("v_{}_{n}", t.name()),
            Type::Tensor { dtype, .. } => format!("tensor_{}", dtype.name()),
            Type::Func { .. } | Type::Grad { .. } => "fn".to_string(),
            Type::Error => "error".to_string(),
        }
    }

    /// The C type of a value of `ty`.
    pub fn c_type(&self, ty: &Type) -> String {
        match ty {
            Type::Prim(p) => match p {
                Prim::I8 => "int8_t",
                Prim::I16 => "int16_t",
                Prim::I32 => "int32_t",
                Prim::I64 => "int64_t",
                Prim::U8 => "uint8_t",
                Prim::U16 => "uint16_t",
                Prim::U32 => "uint32_t",
                Prim::U64 => "uint64_t",
                Prim::F32 => "float",
                Prim::F64 => "double",
                Prim::Bool => "bool",
                Prim::Str => "sct_str",
                Prim::Py => "sct_py",
                Prim::None => "sct_none",
                // Only inside of a tensor type.
                Prim::Packed => "void",
            }
            .to_string(),
            Type::List(_) | Type::Dict(..) | Type::Set(_) => format!("sct_{} *", Self::mangle(ty)),
            Type::Struct(_) => format!("sct_{} *", Self::mangle(ty)),
            Type::Vec(..) | Type::Enum(_) | Type::Option(_) | Type::Result(..) => {
                format!("sct_{}", Self::mangle(ty))
            }
            Type::Tensor { .. } => "sct_tensor".to_string(),
            Type::Func { .. } | Type::Grad { .. } => "sct_fn".to_string(),
            Type::Error => "sct_none".to_string(),
        }
    }

    /// The tag name used in C for the struct behind a list or struct pointer.
    pub fn struct_tag(ty: &Type) -> String {
        format!("sct_{}", Self::mangle(ty))
    }

    /// The zero value used to initialise a local of this type.
    pub fn zero(&self, ty: &Type) -> &'static str {
        match ty {
            Type::Prim(Prim::Str)
            | Type::Vec(..)
            | Type::Enum(_)
            | Type::Option(_)
            | Type::Result(..) => "{0}",
            Type::Prim(Prim::F32 | Prim::F64) => "0.0",
            Type::Prim(Prim::Py)
            | Type::List(_)
            | Type::Dict(..)
            | Type::Set(_)
            | Type::Struct(_)
            | Type::Tensor { .. }
            | Type::Func { .. }
            | Type::Grad { .. } => "NULL",
            _ => "0",
        }
    }

    /// Is the payload slot `index` of variant `variant` of enum-like type `ty` stored through a
    /// pointer (because the payload contains the enum itself)?
    pub fn is_boxed(&self, ty: &Type, variant: usize, index: usize) -> bool {
        self.boxed.contains(&(Self::mangle(ty), variant, index))
    }

    fn compute_boxed(&mut self) {
        let enums: Vec<Type> = self
            .all
            .iter()
            .filter(|t| Self::is_enum_like(t))
            .cloned()
            .collect();
        let mut boxed = HashSet::new();
        for e in &enums {
            let Some(vs) = self.variants(e) else { continue };
            for (vi, (_, payload)) in vs.iter().enumerate() {
                for (pi, p) in payload.iter().enumerate() {
                    let mut seen = HashSet::new();
                    if self.contains_by_value(p, e, &mut seen) {
                        boxed.insert((Self::mangle(e), vi, pi));
                    }
                }
            }
        }
        self.boxed = boxed;
    }

    /// Does a value of type `ty` contain a value of type `target` inside it (not through a pointer)?
    fn contains_by_value(&self, ty: &Type, target: &Type, seen: &mut HashSet<String>) -> bool {
        if ty == target {
            return true;
        }
        if !Self::is_enum_like(ty) || !seen.insert(Self::mangle(ty)) {
            return false;
        }
        self.variants(ty).is_some_and(|vs| {
            vs.iter()
                .flat_map(|(_, p)| p)
                .any(|p| self.contains_by_value(p, target, seen))
        })
    }

    /// The enum-like types in an order where each comes after the ones it holds by value. (A boxed
    /// payload does not count: it only needs a pointer.)
    pub fn enums_in_order(&self) -> Vec<Type> {
        let mut out: Vec<Type> = Vec::new();
        let enums: Vec<Type> = self
            .all
            .iter()
            .filter(|t| Self::is_enum_like(t))
            .cloned()
            .collect();
        let mut visiting: HashSet<String> = HashSet::new();
        for e in &enums {
            self.visit(e, &mut out, &mut visiting);
        }
        out
    }

    fn visit(&self, ty: &Type, out: &mut Vec<Type>, visiting: &mut HashSet<String>) {
        if out.contains(ty) || !visiting.insert(Self::mangle(ty)) {
            return;
        }
        if let Some(vs) = self.variants(ty) {
            for (vi, (_, payload)) in vs.iter().enumerate() {
                for (pi, p) in payload.iter().enumerate() {
                    if !self.is_boxed(ty, vi, pi) && Self::is_enum_like(p) {
                        self.visit(p, out, visiting);
                    }
                }
            }
        }
        out.push(ty.clone());
    }
}

/// A Scepter name as part of a C identifier: module names contain dots (`geo.Point`).
pub fn c_ident(name: &str) -> String {
    name.replace('.', "__")
}

// ---- C literals ----

/// A C string literal for these bytes. Every byte outside printable ASCII is an octal escape (three
/// digits, so a following digit cannot be swallowed), and `?` is escaped to avoid trigraphs.
pub fn c_string(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push('"');
    for &b in bytes {
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            b'?' => out.push_str("\\?"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\{b:03o}")),
        }
    }
    out.push('"');
    out
}

/// A C double literal for `v`, exact: a hexadecimal floating constant.
pub fn c_double(v: f64) -> String {
    if v.is_nan() {
        return "NAN".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "(-INFINITY)" } else { "INFINITY" }.to_string();
    }
    let bits = v.to_bits();
    let sign = if bits >> 63 == 1 { "-" } else { "" };
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let hex = format!("{frac:013x}");
    let hex = hex.trim_end_matches('0');
    let point = if hex.is_empty() {
        String::new()
    } else {
        format!(".{hex}")
    };
    if exp == 0 {
        if frac == 0 {
            return format!("({sign}0x0p+0)");
        }
        return format!("({sign}0x0{point}p-1022)");
    }
    format!("({sign}0x1{point}p{:+})", exp - 1023)
}

/// A C integer literal of the given integer type.
pub fn c_int(v: i128, ty: &Type) -> String {
    let Some(p) = ty.prim() else {
        return v.to_string();
    };
    match p {
        Prim::I64 => {
            if v == i128::from(i64::MIN) {
                "INT64_MIN".to_string()
            } else {
                format!("INT64_C({v})")
            }
        }
        Prim::U64 => format!("UINT64_C({v})"),
        Prim::I32 => {
            if v == i128::from(i32::MIN) {
                "INT32_MIN".to_string()
            } else {
                format!("INT32_C({v})")
            }
        }
        Prim::U32 => format!("UINT32_C({v})"),
        _ => format!(
            "(({}){v})",
            match p {
                Prim::I8 => "int8_t",
                Prim::I16 => "int16_t",
                Prim::U8 => "uint8_t",
                _ => "uint16_t",
            }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(c_string(b"hi"), "\"hi\"");
        assert_eq!(c_string(b"a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(c_string("é\n?".as_bytes()), "\"\\303\\251\\012\\?\"");
        assert_eq!(c_string(b"\0"), "\"\\000\"");
    }

    #[test]
    fn doubles_are_exact_hex_floats() {
        assert_eq!(c_double(1.0), "(0x1p+0)");
        assert_eq!(c_double(1.5), "(0x1.8p+0)");
        assert_eq!(c_double(-2.0), "(-0x1p+1)");
        assert_eq!(c_double(0.0), "(0x0p+0)");
        assert_eq!(c_double(-0.0), "(-0x0p+0)");
        assert_eq!(c_double(0.1), "(0x1.999999999999ap-4)");
        assert_eq!(c_double(f64::INFINITY), "INFINITY");
        assert_eq!(c_double(5e-324), "(0x0.0000000000001p-1022)");
    }

    #[test]
    fn integers_have_the_right_suffix() {
        assert_eq!(c_int(5, &scepter_sema::types::I64), "INT64_C(5)");
        assert_eq!(
            c_int(-9223372036854775808, &scepter_sema::types::I64),
            "INT64_MIN"
        );
        assert_eq!(c_int(255, &scepter_sema::types::U8), "((uint8_t)255)");
        assert_eq!(c_int(-5, &scepter_sema::types::I8), "((int8_t)-5)");
        assert_eq!(
            c_int(18446744073709551615, &scepter_sema::types::U64),
            "UINT64_C(18446744073709551615)"
        );
    }
}
