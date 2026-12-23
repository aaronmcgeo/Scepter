//! Snapshot tests: the token dump and the AST dump of every example program.
//!
//! The snapshots are the output of the Python prototype too (see `tools/frontend_diff.py`, which
//! compares both front ends on every example and on mutated programs), so they are reviewed
//! reference output, not just a record of whatever the Rust code printed once.
//!
//! To accept intended changes: `INSTA_UPDATE=always cargo test -p scepter-syntax`, then review
//! `git diff`.

use std::fs;
use std::path::PathBuf;

use scepter_syntax::dump::{dump_ast, dump_tokens};
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

fn examples() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("examples directory")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "scep"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            (name, text)
        })
        .collect()
}

#[test]
fn there_are_twenty_examples() {
    assert_eq!(examples().len(), 20);
}

#[test]
fn token_snapshots_of_every_example() {
    for (name, text) in examples() {
        let tokens = lex(&Source::new(&format!("{name}.scep"), &text)).expect("lexes");
        insta::assert_snapshot!(format!("{name}.tokens"), dump_tokens(&tokens));
    }
}

#[test]
fn ast_snapshots_of_every_example() {
    for (name, text) in examples() {
        let source = Source::new(&format!("{name}.scep"), &text);
        // Examples 16 to 18 are *type* errors: they still lex and parse.
        let module = parse(lex(&source).expect("lexes")).expect("parses");
        insta::assert_snapshot!(format!("{name}.ast"), dump_ast(&module));
    }
}
