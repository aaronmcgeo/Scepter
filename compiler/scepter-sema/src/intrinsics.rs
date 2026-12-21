//! The standard library's intrinsics (`stdlib/intrinsics.txt`): their names and signatures. The
//! prototype reads the same file, so both checkers accept exactly the same calls.

use std::sync::OnceLock;

use crate::types::{Prim, Type, primitive_by_name};

const TABLE: &str = include_str!("../../../stdlib/intrinsics.txt");

/// name -> (parameter types, result type)
fn table() -> &'static Vec<(String, Vec<Type>, Type)> {
    static PARSED: OnceLock<Vec<(String, Vec<Type>, Type)>> = OnceLock::new();
    PARSED.get_or_init(|| {
        let prim = |name: &str| -> Type {
            Type::Prim(primitive_by_name(name.trim()).unwrap_or(Prim::None))
        };
        TABLE
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim())
            .filter(|l| !l.is_empty())
            .filter_map(|l| {
                let (head, ret) = l.split_once("->")?;
                let (name, params) = head.trim().split_once('(')?;
                let params = params.trim().trim_end_matches(')');
                let params = params
                    .split(',')
                    .filter(|p| !p.trim().is_empty())
                    .map(prim)
                    .collect();
                Some((name.trim().to_string(), params, prim(ret)))
            })
            .collect()
    })
}

/// The signature of intrinsic `name`, if there is one.
pub fn intrinsic(name: &str) -> Option<(Vec<Type>, Type)> {
    table()
        .iter()
        .find(|(n, _, _)| n == name)
        .map(|(_, p, r)| (p.clone(), r.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_parses() {
        assert!(table().len() >= 30);
        let (params, ret) = intrinsic("__str_find").unwrap();
        assert_eq!(params.len(), 3);
        assert_eq!(ret, Type::Prim(Prim::I64));
        assert_eq!(intrinsic("__sleep_ms").unwrap().1, Type::Prim(Prim::None));
        assert!(intrinsic("print").is_none());
    }
}
