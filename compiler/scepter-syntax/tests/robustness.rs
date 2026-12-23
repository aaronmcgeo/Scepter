//! Robustness: flip a random byte in a real program and run the front end. It must never panic or
//! hang: it either reports diagnostics or succeeds. 200 seeded cases per run (the mutation test of
//! PHASE2_PROMPT.md section 6).

use std::fs;
use std::path::PathBuf;

use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

/// A tiny xorshift generator, so the test needs no `rand` crate and is reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn programs() -> Vec<Vec<u8>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    for dir in ["examples", "tests/conformance", "tests/corpus"] {
        let Ok(entries) = fs::read_dir(root.join(dir)) else {
            continue;
        };
        let mut paths: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.extension().is_some_and(|e| e == "scep") {
                out.push(fs::read(p).unwrap());
            }
        }
    }
    out
}

#[test]
fn random_byte_flips_never_crash_the_front_end() {
    let programs = programs();
    assert!(!programs.is_empty());
    let mut rng = Rng(0x5eed_2026);
    for case in 0..200 {
        let mut bytes = programs[rng.below(programs.len())].clone();
        for _ in 0..1 + rng.below(3) {
            let i = rng.below(bytes.len());
            bytes[i] = (rng.next() & 0xff) as u8;
        }
        // The driver refuses invalid UTF-8 before lexing; here we replace bad bytes and carry on.
        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        let source = Source::new("fuzz.scep", &text);
        if let Ok(tokens) = lex(&source) {
            let _ = parse(tokens); // either Ok or a list of diagnostics; never a panic
        }
        let _ = case;
    }
}

#[test]
fn deeply_nested_input_is_an_error_not_a_crash() {
    // 150 levels of parentheses: past MAX_DEPTH, so E0210; 60 levels are fine. Test threads have
    // a small stack, so run on one with the size the driver uses.
    let handle = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let run = |depth: usize| {
                let text = format!(
                    "def f():
    x = {}1{}
",
                    "(".repeat(depth),
                    ")".repeat(depth)
                );
                parse(lex(&Source::new("deep.scep", &text)).unwrap())
            };
            assert!(run(60).is_ok());
            let err = run(150).unwrap_err();
            assert_eq!(err.diagnostics[0].code, "E0210");
        })
        .unwrap();
    handle.join().unwrap();
}
