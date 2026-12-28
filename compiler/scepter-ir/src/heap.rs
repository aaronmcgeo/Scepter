//! Which types hold counted heap references. The memory passes and both back ends ask this.

use std::collections::HashSet;

use scepter_sema::{Prim, Type, shapes};

use crate::sir::Program;

/// `ty` without tensor shapes: after the checker, a tensor type is `Tensor[dtype]`. Only a local that
/// is itself a tensor keeps its shape, as information for Vizier.
pub fn erase(ty: &Type) -> Type {
    shapes::map_dims(ty, &|_| shapes::unknown())
}

/// Are values of these types the same to the program that runs?
pub fn same_type(a: &Type, b: &Type) -> bool {
    match (a, b) {
        (Type::Tensor { dtype: x, .. }, Type::Tensor { dtype: y, .. }) => x == y,
        _ => a == b,
    }
}

/// Does a value of `ty` hold (or contain) a counted heap reference?
pub fn needs_rc(ty: &Type, program: &Program) -> bool {
    let mut visiting = HashSet::new();
    needs(ty, program, &mut visiting)
}

fn needs(ty: &Type, program: &Program, visiting: &mut HashSet<String>) -> bool {
    match ty {
        Type::Prim(Prim::Str | Prim::Py)
        | Type::List(_)
        | Type::Dict(..)
        | Type::Set(_)
        | Type::Struct(_)
        | Type::Tensor { .. } => true,
        Type::Option(e) => needs(e, program, visiting),
        Type::Result(a, b) => needs(a, program, visiting) || needs(b, program, visiting),
        Type::Enum(name) => {
            // An enum that contains itself is stored through a box, which is a heap object.
            if !visiting.insert(name.clone()) {
                return true;
            }
            let found = program
                .enums
                .iter()
                .find(|e| &e.name == name)
                .is_some_and(|e| {
                    e.variants
                        .iter()
                        .flat_map(|(_, p)| p)
                        .any(|p| needs(p, program, visiting))
                });
            visiting.remove(name);
            found
        }
        _ => false,
    }
}
