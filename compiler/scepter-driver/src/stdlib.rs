//! The standard library, built into the compiler so that an installed `scepter` needs no files
//! next to it. The sources live in `stdlib/std/`; add each new module to `FILES`.

const FILES: &[(&str, &str)] = &[
    ("std/env.sct", include_str!("../../../stdlib/std/env.sct")),
    ("std/fmt.sct", include_str!("../../../stdlib/std/fmt.sct")),
    ("std/fs.sct", include_str!("../../../stdlib/std/fs.sct")),
    ("std/io.sct", include_str!("../../../stdlib/std/io.sct")),
    ("std/math.sct", include_str!("../../../stdlib/std/math.sct")),
    (
        "std/random.sct",
        include_str!("../../../stdlib/std/random.sct"),
    ),
    (
        "std/string.sct",
        include_str!("../../../stdlib/std/string.sct"),
    ),
    ("std/time.sct", include_str!("../../../stdlib/std/time.sct")),
];

/// The source of a standard-library file such as `std/math.sct`.
pub fn find(name: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| *text)
}

#[cfg(test)]
mod tests {
    /// Every file in stdlib/std is listed (a forgotten module would only fail when imported).
    #[test]
    fn every_module_is_embedded() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/std");
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = format!("std/{}", entry.unwrap().file_name().to_string_lossy());
            assert!(super::find(&name).is_some(), "{name} is not in FILES");
        }
    }
}
