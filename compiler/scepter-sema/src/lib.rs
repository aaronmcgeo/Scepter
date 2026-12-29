//! Scepter semantic analysis: types, name resolution and the type checker.
//!
//! `check(&module)` either returns the diagnostics (E03xx and E04xx) or a [`Checked`] value: the
//! type of every expression and the resolved meaning of every name, call and attribute, which is
//! what the lowering to SIR consumes.

pub mod checker;
pub mod intrinsics;
pub mod race;
pub mod shapes;
pub mod suggest;
pub mod types;

pub use checker::{
    AttrKind, CallKind, Checked, EnumInfo, FuncSig, NameKind, PY_ERROR, Property, StructInfo,
    check, check_tolerant, is_builtin_function, literal_like,
};
pub use types::{Dim, Prim, Type};
