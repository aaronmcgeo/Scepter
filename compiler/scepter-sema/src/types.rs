//! Type representations used by the checker. A port of `prototype/scepter_proto/types.py`.
//!
//! A `Type` is a small value; two types are the same type when they compare equal, so the checker
//! can simply write `actual == expected`. Struct and enum types are identified by name.
//! `Display` gives the text shown in error messages, like `list[i64]` or `Tensor[f32, B, 10]`.

use std::fmt;

/// The primitive types: `i8` to `u64`, `f32`, `f64`, `bool`, `str` and `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prim {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Bool,
    Str,
    None,
    /// An object of Python; what it is, is only known when the program runs (checker/python.rs).
    Py,
    /// Only as the item type of a tensor: numbers as a file stores them. Which format, the tensor knows when
    /// the program runs. Not in `ALL`: it is not a type of its own.
    Packed,
}

impl Prim {
    pub const ALL: [Prim; 14] = [
        Prim::I8,
        Prim::I16,
        Prim::I32,
        Prim::I64,
        Prim::U8,
        Prim::U16,
        Prim::U32,
        Prim::U64,
        Prim::F32,
        Prim::F64,
        Prim::Bool,
        Prim::Str,
        Prim::None,
        Prim::Py,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Prim::I8 => "i8",
            Prim::I16 => "i16",
            Prim::I32 => "i32",
            Prim::I64 => "i64",
            Prim::U8 => "u8",
            Prim::U16 => "u16",
            Prim::U32 => "u32",
            Prim::U64 => "u64",
            Prim::F32 => "f32",
            Prim::F64 => "f64",
            Prim::Bool => "bool",
            Prim::Str => "str",
            Prim::None => "None",
            Prim::Py => "py",
            Prim::Packed => "packed",
        }
    }

    pub fn is_int(self) -> bool {
        matches!(
            self,
            Prim::I8
                | Prim::I16
                | Prim::I32
                | Prim::I64
                | Prim::U8
                | Prim::U16
                | Prim::U32
                | Prim::U64
        )
    }

    pub fn is_signed(self) -> bool {
        matches!(self, Prim::I8 | Prim::I16 | Prim::I32 | Prim::I64)
    }

    /// Can a SIMD vector hold lanes of this type? (The widths every target has: 32 and 64 bits.)
    pub fn in_vector(&self) -> bool {
        matches!(self, Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64)
    }

    /// The whole-number type of the same width: what a comparison of these lanes gives.
    pub fn mask(self) -> Prim {
        if self.bits() == 32 {
            Prim::I32
        } else {
            Prim::I64
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Prim::F32 | Prim::F64)
    }

    /// The smallest and largest value of an integer type (None for the other primitives).
    pub fn int_range(self) -> Option<(i128, i128)> {
        Some(match self {
            Prim::I8 => (-(1 << 7), (1 << 7) - 1),
            Prim::I16 => (-(1 << 15), (1 << 15) - 1),
            Prim::I32 => (-(1 << 31), (1 << 31) - 1),
            Prim::I64 => (-(1 << 63), (1 << 63) - 1),
            Prim::U8 => (0, (1 << 8) - 1),
            Prim::U16 => (0, (1 << 16) - 1),
            Prim::U32 => (0, (1 << 32) - 1),
            Prim::U64 => (0, (1 << 64) - 1),
            _ => return None,
        })
    }

    /// The width in bits of a number type.
    pub fn bits(self) -> u32 {
        match self {
            Prim::I8 | Prim::U8 => 8,
            Prim::I16 | Prim::U16 => 16,
            Prim::I32 | Prim::U32 | Prim::F32 => 32,
            Prim::I64 | Prim::U64 | Prim::F64 => 64,
            _ => 0,
        }
    }
}

/// The primitive named in the source, including the aliases `int` (= i64) and `float` (= f64).
pub fn primitive_by_name(name: &str) -> Option<Prim> {
    match name {
        "int" => Some(Prim::I64),
        "float" => Some(Prim::F64),
        _ => Prim::ALL.iter().copied().find(|p| p.name() == name),
    }
}

/// Every name that denotes a primitive type in the source, in the prototype's order.
pub fn primitive_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Prim::ALL.iter().map(|p| p.name()).collect();
    names.push("int");
    names.push("float");
    names
}

/// A dimension of a tensor type.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Dim {
    Size(u128),
    Name(String),
    /// `?`: known only at run time.
    Dyn,
    /// `*S`: any number of dimensions. `*?` (never written) is a shape nothing is known about.
    Rest(String),
}

impl fmt::Display for Dim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Dim::Size(n) => write!(f, "{n}"),
            Dim::Name(s) => write!(f, "{s}"),
            Dim::Dyn => write!(f, "?"),
            Dim::Rest(s) => write!(f, "*{s}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Prim(Prim),
    List(Box<Type>),
    Option(Box<Type>),
    Result(Box<Type>, Box<Type>),
    /// `dict[K, V]`: a hash map in insertion order (P3-M5). Keys are integers, bool or str.
    Dict(Box<Type>, Box<Type>),
    /// `set[T]`: a hash set in insertion order.
    Set(Box<Type>),
    /// `vec[f32, 8]`: a SIMD vector, a plain value (DQ-37).
    Vec(Prim, u32),
    Struct(String),
    Enum(String),
    Tensor {
        dtype: Prim,
        dims: Vec<Dim>,
    },
    Func {
        params: Vec<Type>,
        ret: Box<Type>,
    },
    /// `grad(f)`: a function that computes the gradient of `func` for the parameters `wrt` (P4-M5).
    Grad {
        func: String,
        wrt: Vec<usize>,
        /// The result is a record with the value and every gradient.
        record: bool,
        params: Vec<Type>,
        ret: Box<Type>,
    },
    /// The type of an expression that already has an error. It matches everything, so one mistake
    /// does not cause a chain of follow-up errors.
    Error,
}

pub const I8: Type = Type::Prim(Prim::I8);
pub const I16: Type = Type::Prim(Prim::I16);
pub const I32: Type = Type::Prim(Prim::I32);
pub const I64: Type = Type::Prim(Prim::I64);
pub const U8: Type = Type::Prim(Prim::U8);
pub const U16: Type = Type::Prim(Prim::U16);
pub const U32: Type = Type::Prim(Prim::U32);
pub const U64: Type = Type::Prim(Prim::U64);
pub const F32: Type = Type::Prim(Prim::F32);
pub const F64: Type = Type::Prim(Prim::F64);
pub const BOOL: Type = Type::Prim(Prim::Bool);
pub const STR: Type = Type::Prim(Prim::Str);
pub const NONE: Type = Type::Prim(Prim::None);
pub const PY: Type = Type::Prim(Prim::Py);

impl Type {
    pub fn prim(&self) -> Option<Prim> {
        match self {
            Type::Prim(p) => Some(*p),
            _ => None,
        }
    }

    pub fn is_int(&self) -> bool {
        self.prim().is_some_and(Prim::is_int)
    }

    pub fn is_signed_int(&self) -> bool {
        self.prim().is_some_and(Prim::is_signed)
    }

    pub fn is_float(&self) -> bool {
        self.prim().is_some_and(Prim::is_float)
    }

    pub fn is_numeric(&self) -> bool {
        self.is_int() || self.is_float()
    }

    /// Is an object of Python in a value of this type? `inside`: the types in a struct or an enum.
    pub fn holds_object(&self, inside: &dyn Fn(&str) -> Vec<Type>) -> bool {
        fn look(
            t: &Type,
            inside: &dyn Fn(&str) -> Vec<Type>,
            seen: &mut std::collections::HashSet<String>,
        ) -> bool {
            match t {
                Type::Prim(p) => *p == Prim::Py,
                Type::List(t) | Type::Option(t) | Type::Set(t) => look(t, inside, seen),
                Type::Result(a, b) | Type::Dict(a, b) => {
                    look(a, inside, seen) || look(b, inside, seen)
                }
                Type::Struct(name) | Type::Enum(name) => {
                    seen.insert(name.clone()) && inside(name).iter().any(|t| look(t, inside, seen))
                }
                _ => false,
            }
        }
        look(self, inside, &mut std::collections::HashSet::new())
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Type::Error)
    }

    pub fn is_none(&self) -> bool {
        *self == NONE
    }

    pub fn list(elem: Type) -> Type {
        Type::List(Box::new(elem))
    }

    pub fn option(elem: Type) -> Type {
        Type::Option(Box::new(elem))
    }

    pub fn result(ok: Type, err: Type) -> Type {
        Type::Result(Box::new(ok), Box::new(err))
    }

    /// Can values of this type be dict keys or set items? (Integers, bool and str.)
    pub fn is_hashable(&self) -> bool {
        self.is_int() || matches!(self, Type::Prim(Prim::Bool | Prim::Str))
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Prim(p) => f.write_str(p.name()),
            Type::List(e) => write!(f, "list[{e}]"),
            Type::Option(e) => write!(f, "Option[{e}]"),
            Type::Result(ok, err) => write!(f, "Result[{ok}, {err}]"),
            Type::Dict(k, v) => write!(f, "dict[{k}, {v}]"),
            Type::Set(e) => write!(f, "set[{e}]"),
            Type::Vec(t, n) => write!(f, "vec[{}, {n}]", t.name()),
            Type::Struct(n) | Type::Enum(n) => f.write_str(n),
            Type::Tensor { dtype, dims } => {
                write!(f, "Tensor[{}", dtype.name())?;
                for d in dims {
                    write!(f, ", {d}")?;
                }
                f.write_str("]")
            }
            Type::Func { params, ret } | Type::Grad { params, ret, .. } => {
                let ps: Vec<String> = params.iter().map(ToString::to_string).collect();
                write!(f, "fn({}) -> {ret}", ps.join(", "))
            }
            Type::Error => f.write_str("<error>"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_matches_the_prototype() {
        assert_eq!(Type::list(I64).to_string(), "list[i64]");
        assert_eq!(Type::result(I64, STR).to_string(), "Result[i64, str]");
        let t = Type::Tensor {
            dtype: Prim::F32,
            dims: vec![Dim::Name("B".into()), Dim::Size(10)],
        };
        assert_eq!(t.to_string(), "Tensor[f32, B, 10]");
        let f = Type::Func {
            params: vec![F64, I64],
            ret: Box::new(F64),
        };
        assert_eq!(f.to_string(), "fn(f64, i64) -> f64");
        assert_eq!(Type::Error.to_string(), "<error>");
    }

    #[test]
    fn aliases_and_ranges() {
        assert_eq!(primitive_by_name("int"), Some(Prim::I64));
        assert_eq!(primitive_by_name("float"), Some(Prim::F64));
        assert_eq!(primitive_by_name("nope"), None);
        assert_eq!(Prim::I8.int_range(), Some((-128, 127)));
        assert_eq!(Prim::U64.int_range(), Some((0, 18_446_744_073_709_551_615)));
        assert_eq!(Prim::F64.int_range(), None);
        assert!(I8.is_signed_int() && !U8.is_signed_int());
    }
}
