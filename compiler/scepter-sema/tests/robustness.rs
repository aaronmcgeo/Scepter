//! Robustness of the whole front half: flip random bytes in real programs and run lex, parse and
//! check. It must never panic or hang; it either reports diagnostics or succeeds. 300 seeded cases.

use std::fs;
use std::path::PathBuf;

use scepter_sema::check;
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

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
fn random_byte_flips_never_crash_the_checker() {
    std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .spawn(|| {
            let programs = programs();
            assert!(programs.len() > 300);
            let mut rng = Rng(0x00c0_ffee_2026);
            for _ in 0..300 {
                let mut bytes = programs[rng.below(programs.len())].clone();
                for _ in 0..1 + rng.below(3) {
                    let i = rng.below(bytes.len());
                    bytes[i] = (rng.next() & 0xff) as u8;
                }
                let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                let source = Source::new("fuzz.scep", &text);
                if let Ok(tokens) = lex(&source)
                    && let Ok(module) = parse(tokens)
                {
                    let _ = check(&module); // Ok or diagnostics; never a panic
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
