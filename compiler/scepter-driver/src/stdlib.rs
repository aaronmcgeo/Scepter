//! The standard library, built into the compiler so that an installed `scepter` needs no files
//! next to it. The sources live in `stdlib/std/`; add each new module to `FILES`.

const FILES: &[(&str, &str)] = &[("std/math.sct", include_str!("../../../stdlib/std/math.sct"))];

/// The source of a standard-library file such as `std/math.sct`.
pub fn find(name: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| *text)
}
