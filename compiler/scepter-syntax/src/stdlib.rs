//! The standard library, built into the compiler so that an installed `scepter` needs no files
//! next to it (and into the language server). The sources live in `stdlib/`; add each new module to `FILES`.

pub const FILES: &[(&str, &str)] = &[
    ("orb.scep", include_str!("../../../stdlib/orb.scep")),
    (
        "orb/data.scep",
        include_str!("../../../stdlib/orb/data.scep"),
    ),
    ("orb/nn.scep", include_str!("../../../stdlib/orb/nn.scep")),
    (
        "orb/optim.scep",
        include_str!("../../../stdlib/orb/optim.scep"),
    ),
    ("std/env.scep", include_str!("../../../stdlib/std/env.scep")),
    ("std/fmt.scep", include_str!("../../../stdlib/std/fmt.scep")),
    ("std/fs.scep", include_str!("../../../stdlib/std/fs.scep")),
    ("std/io.scep", include_str!("../../../stdlib/std/io.scep")),
    (
        "std/math.scep",
        include_str!("../../../stdlib/std/math.scep"),
    ),
    (
        "std/random.scep",
        include_str!("../../../stdlib/std/random.scep"),
    ),
    (
        "std/string.scep",
        include_str!("../../../stdlib/std/string.scep"),
    ),
    (
        "std/time.scep",
        include_str!("../../../stdlib/std/time.scep"),
    ),
];

/// The source of a standard-library file such as `std/math.scep`.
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
