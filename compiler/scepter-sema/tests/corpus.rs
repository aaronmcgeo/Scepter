//! Regression tests against the prototype: the checker's answer for every program in
//! `tests/corpus/` (collected from the prototype's own tests by `tools/harvest_corpus.py`) and for
//! every example must equal the prototype's answer, character for character, diagnostics included.
//!
//! `tests/corpus/expected_check.txt` was written by the Python prototype, so it is reference output
//! and not a record of what the Rust code once printed.

use std::fs;
use std::path::PathBuf;

use scepter_sema::check;
use scepter_syntax::diagnostics::{Diagnostic, render_all};
use scepter_syntax::lexer::lex;
use scepter_syntax::modules::{SourceMap, load_program, shown_name};
use scepter_syntax::source::Source;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// What `scepter check` prints and returns for `text`: (exit code, stdout + stderr).
fn run_check(name: &str, text: &str) -> (i32, String) {
    let source = Source::new(name, text);
    let fail = |diags: &[Diagnostic]| (65, render_all(diags, &source));
    if let Err(e) = lex(&source) {
        return fail(&e.diagnostics);
    }
    // Like the driver: load any imported modules (none of them exist next to the corpus).
    let mut smap = SourceMap::new(Source::new(name, text));
    let reader = |path: &[String]| Err(shown_name(path, name));
    let module = match load_program(&mut smap, &reader) {
        Ok(m) => m,
        Err(e) => return (65, smap.render_all(&e.diagnostics)),
    };
    match check(&module) {
        Ok(_) => (0, "ok\n".to_string()),
        Err(e) => (65, smap.render_all(&e.diagnostics)),
    }
}

/// The compiler is recursive; like the driver, run it on a thread with a big stack. (The corpus
/// holds programs nested 150 levels deep, which the parser rejects with E0210 at level 100.)
fn on_big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn every_corpus_program_gets_the_prototypes_answer() {
    on_big_stack(every_corpus_program);
}

fn every_corpus_program() {
    let dir = root().join("tests/corpus");
    let mut expected =
        fs::read_to_string(dir.join("expected_check.txt")).expect("expected_check.txt");
    let mut got = String::new();
    let mut count = 0;
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "scep"))
        .collect();
    names.sort();
    for path in names {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = fs::read_to_string(&path).unwrap();
        // Tensors and `grad` follow spec v0.3; the prototype is frozen at v0.2. Statements at the top level are allowed since v0.6.
        let section = format!("=== {name} exit ");
        let told = expected.find(&section).is_some_and(|i| {
            let end = expected[i + 4..]
                .find("=== ")
                .unwrap_or(expected.len() - i - 4);
            expected[i..i + 4 + end].contains("statement not allowed at the top level")
        });
        if text.contains("Tensor[") || text.contains("grad(") || told {
            if let Some(i) = expected.find(&section) {
                let end = expected[i + 4..]
                    .find("=== ")
                    .map_or(expected.len(), |k| i + 4 + k);
                expected.replace_range(i..end, "");
            }
            continue;
        }
        let (code, out) = run_check(&name, &text);
        got.push_str(&format!("=== {name} exit {code}\n{out}"));
        count += 1;
    }
    assert!(
        count > 300,
        "the corpus should have 300+ programs, found {count}"
    );
    if got != expected {
        // Show the first differing section, which is far more useful than two huge strings.
        let (g, e): (Vec<&str>, Vec<&str>) = (
            got.split("=== ").collect(),
            expected.split("=== ").collect(),
        );
        for (a, b) in g.iter().zip(&e) {
            assert_eq!(a, b, "first difference (rust left, prototype right)");
        }
        assert_eq!(g.len(), e.len(), "different number of programs");
    }
}

#[test]
fn examples_give_their_expected_result() {
    // Every example is `ok`, except 16 to 18, which carry `# expect error[E0xxx]` lines.
    let dir = root().join("examples");
    let mut seen = 0;
    for entry in fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "scep") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        let wanted: Vec<&str> = text
            .lines()
            .filter_map(|l| l.split_once("# expect error[").map(|(_, rest)| &rest[..5]))
            .collect();
        let (code, out) = run_check(&format!("examples/{name}"), &text);
        if wanted.is_empty() {
            assert_eq!((code, out.as_str()), (0, "ok\n"), "{name}");
        } else {
            assert_eq!(code, 65, "{name}");
            for w in wanted {
                assert!(
                    out.contains(&format!("error[{w}]")),
                    "{name}: missing {w} in\n{out}"
                );
            }
        }
        seen += 1;
    }
    assert_eq!(seen, 20);
}

/// The three favourite messages of docs/error-showcase.md, exactly as documented.
#[test]
fn the_error_showcase_is_exact() {
    let showcase = fs::read_to_string(root().join("docs/error-showcase.md")).unwrap();
    for name in ["16_error_types", "17_error_names", "18_error_match"] {
        let path = root().join(format!("examples/{name}.scep"));
        let text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let (_, out) = run_check(&format!("examples/{name}.scep"), &text);
        assert!(
            showcase.contains(out.trim_end()),
            "{name} differs from the showcase:\n{out}"
        );
    }
}
