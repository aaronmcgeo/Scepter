//! The standard library, built into the compiler so that an installed `scepter` needs no files
//! next to it (and into the language server). The sources live in `stdlib/`; add each new module to `FILES`.

pub const FILES: &[(&str, &str)] = &[
    ("orb.scep", include_str!("../../../stdlib/orb.scep")),
    (
        "orb/data.scep",
        include_str!("../../../stdlib/orb/data.scep"),
    ),
    (
        "orb/io/config.scep",
        include_str!("../../../stdlib/orb/io/config.scep"),
    ),
    (
        "orb/io/gguf.scep",
        include_str!("../../../stdlib/orb/io/gguf.scep"),
    ),
    (
        "orb/io/json.scep",
        include_str!("../../../stdlib/orb/io/json.scep"),
    ),
    (
        "orb/io/safetensors.scep",
        include_str!("../../../stdlib/orb/io/safetensors.scep"),
    ),
    (
        "orb/quant/formats.scep",
        include_str!("../../../stdlib/orb/quant/formats.scep"),
    ),
    ("orb/nn.scep", include_str!("../../../stdlib/orb/nn.scep")),
    (
        "orb/optim.scep",
        include_str!("../../../stdlib/orb/optim.scep"),
    ),
    ("orb/llm.scep", include_str!("../../../stdlib/orb/llm.scep")),
    ("orb/cpu.scep", include_str!("../../../stdlib/orb/cpu.scep")),
    (
        "orb/tuning.scep",
        include_str!("../../../stdlib/orb/tuning.scep"),
    ),
    (
        "orb/llm/llama.scep",
        include_str!("../../../stdlib/orb/llm/llama.scep"),
    ),
    (
        "orb/llm/weights.scep",
        include_str!("../../../stdlib/orb/llm/weights.scep"),
    ),
    (
        "orb/llm/sample.scep",
        include_str!("../../../stdlib/orb/llm/sample.scep"),
    ),
    (
        "orb/text/bpe.scep",
        include_str!("../../../stdlib/orb/text/bpe.scep"),
    ),
    (
        "orb/text/chat_template.scep",
        include_str!("../../../stdlib/orb/text/chat_template.scep"),
    ),
    (
        "orb/text/pretokenize.scep",
        include_str!("../../../stdlib/orb/text/pretokenize.scep"),
    ),
    (
        "orb/text/unicode.scep",
        include_str!("../../../stdlib/orb/text/unicode.scep"),
    ),
    (
        "orb/text/unicode_data.scep",
        include_str!("../../../stdlib/orb/text/unicode_data.scep"),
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
        "std/testing.scep",
        include_str!("../../../stdlib/std/testing.scep"),
    ),
    (
        "std/python.scep",
        include_str!("../../../stdlib/std/python.scep"),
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
        let mut folders = vec!["std".to_string(), "orb".to_string()];
        while let Some(dir) = folders.pop() {
            for entry in std::fs::read_dir(root.join(&dir)).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{dir}/{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    folders.push(name);
                } else {
                    assert!(super::find(&name).is_some(), "{name} is not in FILES");
                }
            }
        }
    }
}
