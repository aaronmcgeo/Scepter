//! What Windows shows about the program: name and version (src/resource.rs of scepter-driver).

use std::path::Path;
use std::{env, fs};

#[path = "../scepter-driver/src/resource.rs"]
mod resource;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../scepter-driver/src/resource.rs");
    let var = |name: &str| env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    let version = var("CARGO_PKG_VERSION");
    let texts = [
        ("FileDescription", "The Scepter language server"),
        ("ProductName", "Scepter"),
        ("CompanyName", "Aaron McGeo B.J"),
        ("LegalCopyright", "Apache License 2.0"),
        ("OriginalFilename", "scepter-lsp.exe"),
        ("FileVersion", &version),
        ("ProductVersion", &version),
    ];
    let (name, bytes) = if var("CARGO_CFG_TARGET_ENV") == "msvc" {
        ("about.res", Some(resource::res(&version, &texts)))
    } else {
        let arch = var("CARGO_CFG_TARGET_ARCH");
        ("about.o", resource::object(&arch, &version, &texts))
    };
    let file = Path::new(&var("OUT_DIR")).join(name);
    // Without it the program works too.
    if let Some(bytes) = bytes
        && fs::write(&file, bytes).is_ok()
    {
        println!("cargo:rustc-link-arg-bins={}", file.display());
    }
}
