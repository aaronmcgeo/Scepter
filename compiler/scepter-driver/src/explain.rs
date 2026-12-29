//! `scepter explain E0401`: the part of docs/errors.md about a code.

use std::io::IsTerminal;

use scepter_syntax::diagnostics::Diagnostic;

use crate::{EXIT_OK, EXIT_USAGE};

const TEXT: &str = include_str!("../../../docs/errors.md");
const PAGE: &str = "https://github.com/aaronmcgeo/Scepter/blob/main/docs/errors.md";

/// The title and the text about a code.
fn about(code: &str) -> Option<&'static str> {
    let start = TEXT.find(&format!("\n### {code}: "))? + "\n### ".len();
    let rest = &TEXT[start..];
    Some(rest[..rest.find("\n#").unwrap_or(rest.len())].trim_end())
}

/// One line for each error.
pub fn all() -> String {
    let titles = TEXT.lines().filter_map(|l| l.strip_prefix("### E"));
    titles
        .map(|t| {
            format!(
                "  E{t}
"
            )
        })
        .collect()
}

pub fn run(args: &[String]) -> u8 {
    let [code] = args else {
        eprintln!("error: use `scepter explain E0401`, with the code of an error");
        return EXIT_USAGE;
    };
    // `e401` and `401` are meant well.
    let digits = code.trim_start_matches(['E', 'e']);
    match about(&format!("E{digits:0>4}")) {
        Some(text) => {
            println!("{text}\n\n{PAGE}");
            EXIT_OK
        }
        None => {
            eprintln!("error: there is no error {code}\n  = help: all of them are in {PAGE}");
            EXIT_USAGE
        }
    }
}

/// After the errors, for people: where there is more.
pub fn offer(diagnostics: &[Diagnostic]) {
    if let Some(first) = diagnostics.first()
        && std::io::stderr().is_terminal()
    {
        eprintln!("More about it: scepter explain {}", first.code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    /// `E0401` and the like in quotes, in the sources in a folder.
    fn codes(folder: &Path, found: &mut BTreeSet<String>) {
        for e in fs::read_dir(folder).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                codes(&path, found);
            } else if path
                .extension()
                .is_some_and(|x| x == "rs" || x == "c" || x == "scep")
            {
                let text = fs::read_to_string(&path).unwrap();
                for (i, _) in text.match_indices("E0") {
                    let code: String = text[i..].chars().take(5).collect();
                    let digits = code[1..].bytes().all(|b| b.is_ascii_digit());
                    let whole = text[..i].ends_with(['"', '[']);
                    if code.len() == 5 && digits && whole {
                        found.insert(code);
                    }
                }
            }
        }
    }

    #[test]
    fn every_error_is_explained() {
        let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut found = BTreeSet::new();
        for folder in [
            "compiler/scepter-syntax/src",
            "compiler/scepter-sema/src",
            "compiler/scepter-vizier/src",
            "runtime",
            "stdlib",
        ] {
            codes(&top.join(folder), &mut found);
        }
        assert!(found.len() > 50, "{found:?}");
        for code in found {
            let text = about(&code).unwrap_or_else(|| panic!("{code} is not in docs/errors.md"));
            assert!(text.lines().count() >= 3, "{code}: {text}");
        }
        assert_eq!(about("E9999"), None);
    }
}
