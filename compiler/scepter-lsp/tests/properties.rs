//! What must hold for every program of the repository that compiles:
//!
//! - wherever a name is used, completion offers that name;
//! - renaming something to a new name works, and renaming it back gives the text from before.
//!
//! Every tenth name is tried; with `SCEPTER_ALL=1` all of them are (`python tasks.py lsp-test --long`).
//! Both fail when the server overlooks a use or a scope, without anybody having to think of the case.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;

use lsp_types::{TextEdit, Uri};
use scepter_lsp::analysis::{Analysis, Doc, Workspace};
use scepter_lsp::complete::complete;
use scepter_lsp::edits::rename;
use scepter_lsp::features::apply;
use scepter_lsp::index::{Kind, Sym, Use};

const PATH: &str = "/nowhere/a.scep";

/// The program's text as the only file of a workspace.
fn workspace(text: &str) -> (Workspace, Rc<Analysis>) {
    let mut ws = Workspace::default();
    let doc = Doc {
        uri: Uri::from_str("file:///nowhere/a.scep").unwrap(),
        path: PATH.to_string(),
        version: 1,
        text: text.into(),
    };
    ws.docs.insert(scepter_lsp::text::key(PATH), doc);
    let a = ws.analysis(PATH).unwrap();
    (ws, a)
}

/// Every program without errors that stands alone, with its name.
fn programs() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for dir in
        "examples examples/ai bench bench/phase4 tests/conformance tests/corpus tests/memory \
                tests/native tests/par tests/stdlib tests/orb_vs_torch"
            .split(' ')
    {
        let entries = fs::read_dir(root.join(dir)).unwrap();
        paths.extend(entries.map(|e| e.unwrap().path()));
    }
    paths.retain(|p| p.extension().is_some_and(|e| e == "scep"));
    paths.sort();
    let mut out = Vec::new();
    for p in paths {
        let text = fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
        if workspace(&text).1.problems.is_empty() {
            out.push((p.display().to_string(), text));
        }
    }
    assert!(out.len() > 250, "only {} programs", out.len());
    out
}

/// Take every tenth, or all.
fn step() -> usize {
    if std::env::var("SCEPTER_ALL").is_ok() {
        1
    } else {
        10
    }
}

fn with_stack(test: fn()) {
    let thread = std::thread::Builder::new().stack_size(256 << 20);
    if let Err(panic) = thread.spawn(test).unwrap().join() {
        std::panic::resume_unwind(panic);
    }
}

/// The last word of a use, and where it starts in the file.
fn word(a: &Analysis, u: &Use) -> (String, usize) {
    let span = a.local(u.span);
    let whole = a.source().slice(span);
    let last = whole.rsplit('.').next().unwrap().to_string();
    let start = span.end - last.chars().count();
    (last, start)
}

#[test]
fn completion_offers_every_name_that_is_used() {
    with_stack(|| {
        let (mut asked, mut seen, mut missed) = (0, 0, Vec::new());
        for (name, text) in programs() {
            let (ws, a) = workspace(&text);
            for u in &a.index.uses {
                let is_def = a.index.defs.get(&u.sym).is_some_and(|d| d.span == u.span);
                let kind = a.index.defs.get(&u.sym).map(|d| d.kind);
                let (word, start) = word(&a, u);
                // Not the sizes in types, and not the inside of the library.
                if is_def || kind == Some(Kind::Dimension) || word.starts_with('_') {
                    continue;
                }
                seen += 1;
                if seen % step() != 0 {
                    continue;
                }
                let line = a.source().span(start, start);
                let offered = complete(&ws, &a, start);
                let found = offered.iter().any(|i| {
                    let label = i.label.trim_end_matches('=');
                    // `io` in `orb.io.json`: the folder is part of what is offered.
                    label.split('.').any(|part| part == word)
                });
                if !found {
                    let labels = offered.iter().take(8).map(|i| i.label.clone());
                    let labels = labels.collect::<Vec<_>>().join(" ");
                    let code = a.source().line_text(line.line);
                    missed.push(format!(
                        "{name}:{}: `{word}` in `{code}`: {labels}",
                        line.line
                    ));
                }
                asked += 1;
            }
        }
        println!("{asked} places");
        let first = missed.iter().take(20).cloned().collect::<Vec<_>>().join(
            "
",
        );
        assert!(
            missed.is_empty(),
            "{} misses:
{first}",
            missed.len()
        );
        assert!(asked > 9000 / step());
    });
}

fn edited(text: &str, edit: &serde_json::Value) -> String {
    let changes = edit["changes"].as_object().unwrap();
    assert_eq!(changes.len(), 1);
    let edits = changes.values().next().unwrap().clone();
    let edits: Vec<TextEdit> = serde_json::from_value(edits).unwrap();
    apply(text, &edits)
}

#[test]
fn renaming_there_and_back_changes_nothing() {
    with_stack(|| {
        let (mut renamed, mut count) = (0, 0);
        for (name, text) in programs() {
            let (ws, a) = workspace(&text);
            let mut seen: Vec<&Sym> = Vec::new();
            for u in &a.index.uses {
                let known = a.index.defs.get(&u.sym);
                let own = known.is_some_and(|d| d.kind != Kind::Module && d.span == u.span);
                let (word, start) = word(&a, u);
                // Names that the language gives a meaning
                let fixed = ["main", "self", "__enter__", "__exit__"].contains(&word.as_str());
                if !own || seen.contains(&&u.sym) || fixed {
                    continue;
                }
                seen.push(&u.sym);
                count += 1;
                if count % step() != 0 {
                    continue;
                }
                let there = rename(&ws, &a, start, "zz_new")
                    .unwrap_or_else(|why| panic!("{name}: `{word}`: {why}"));
                let new = edited(&text, &there);
                assert_ne!(new, text, "{name}: `{word}`");
                let (ws, a) = workspace(&new);
                assert!(a.problems.is_empty(), "{name}: `{word}`:\n{new}");
                // The definition is on the same line, and nothing before it on that line can have moved
                // it except other uses: look for the new name.
                let line = a.source().span(start, start).line;
                let near = a.index.uses.iter().find(|v| {
                    let is_def = a.index.defs.get(&v.sym).is_some_and(|d| d.span == v.span);
                    is_def && a.source().slice(a.local(v.span)) == "zz_new"
                });
                let near = near.unwrap_or_else(|| panic!("{name}:{line}: no zz_new"));
                let at = a.local(near.span).start;
                let back = rename(&ws, &a, at, &word)
                    .unwrap_or_else(|why| panic!("{name}: back to `{word}`: {why}"));
                assert_eq!(edited(&new, &back), text, "{name}: `{word}`");
                renamed += 1;
            }
        }
        println!("{renamed} names");
        assert!(renamed > 1000 / step());
    });
}
