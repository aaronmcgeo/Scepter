//! The `scepter` command line. Filled in step by step; see PROGRESS.md.

#[allow(dead_code)] // wired into `build` and `run` in P2-M4
mod cc;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => println!("scepter {VERSION}"),
        _ => {
            eprintln!(
                "usage: scepter <run|build|check|emit-c> \"<file.sct>\"   (scepter --version)"
            );
            std::process::exit(2);
        }
    }
}
