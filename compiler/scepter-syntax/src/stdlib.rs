//! The standard library, built into the compiler so that an installed `scepter` needs no files
//! next to it (and into the language server). The sources live in `stdlib/`; add each new module to `FILES`.

pub const FILES: &[(&str, &str)] = &[
    ("orb.sct", include_str!("../../../stdlib/orb.sct")),
    ("orb/data.sct", include_str!("../../../stdlib/orb/data.sct")),
    ("orb/nn.sct", include_str!("../../../stdlib/orb/nn.sct")),
    (
        "orb/optim.sct",
        include_str!("../../../stdlib/orb/optim.sct"),
    ),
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
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib");
        for dir in ["std", "orb"] {
            for entry in std::fs::read_dir(root.join(dir)).unwrap() {
                let name = format!("{dir}/{}", entry.unwrap().file_name().to_string_lossy());
                assert!(super::find(&name).is_some(), "{name} is not in FILES");
            }
        }
    }
}
