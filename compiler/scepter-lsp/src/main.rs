//! `scepter-lsp`: the language server on stdin and stdout. `scepter lsp` is the same.

use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().any(|a| a == "--version") {
        println!("scepter-lsp {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    ExitCode::from(scepter_lsp::run_stdio())
}
