//! SIR snapshots: the text form of the lowered, optimized program for every runnable example.
//! `optimize` validates after every pass, so a lowering or pass bug fails here with a clear message.
//!
//! To accept intended changes: `INSTA_UPDATE=always cargo test -p scepter-ir`, then review the diff.

use std::fs;
use std::path::PathBuf;

use scepter_ir::{lower, validate};
use scepter_sema::check;
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;
use scepter_vizier::optimize;

fn examples() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "scep"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (name, fs::read_to_string(&p).unwrap().replace("\r\n", "\n"))
        })
        .collect()
}

fn program(name: &str, text: &str) -> scepter_ir::Program {
    let source = Source::new(&format!("{name}.scep"), text);
    let module = parse(lex(&source).unwrap()).unwrap();
    let checked = check(&module).unwrap_or_else(|e| panic!("{name}: {:?}", e.diagnostics));
    let mut p = lower(&module, &checked);
    validate(&p).unwrap_or_else(|e| panic!("{name} after lowering: {e:#?}"));
    optimize(&mut p).unwrap_or_else(|e| panic!("{name}: {e:#?}"));
    p
}

#[test]
fn sir_snapshots_of_the_runnable_examples() {
    let mut count = 0;
    for (name, text) in examples() {
        if name.starts_with("16_") || name.starts_with("17_") || name.starts_with("18_") {
            continue; // these are compile errors
        }
        insta::assert_snapshot!(name.clone(), program(&name, &text).dump());
        count += 1;
    }
    assert_eq!(count, 17);
}
