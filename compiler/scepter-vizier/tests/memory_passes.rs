//! SIR snapshots of the memory passes on 10 representative functions: each snapshot shows the
//! optimized SIR, then layer 1 (`insert_rc`), then layer 2 (`atom_economy`). They double as
//! documentation of what every pass does (docs/memory-model.md).
//!
//! To accept intended changes: `INSTA_UPDATE=always cargo test -p scepter-ir`, then review the diff.

use scepter_ir::{Program, lower, validate};
use scepter_sema::check;
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;
use scepter_vizier::{atom_economy, insert_rc, optimize};

const PRELUDE: &str = "struct P:
    name: str
    xs: list[i64]

    def rename(self, s: str):
        self.name = s

enum T:
    Leaf(str)
    Node(T, T)
";

/// (snapshot name, the function under test; `main` calls nothing interesting)
const CASES: [(&str, &str); 10] = [
    (
        "01_overwrite_string",
        "def f() -> str:\n    s = \"a\"\n    s = s + \"b\"\n    return s\n",
    ),
    (
        "02_append_loop",
        "def f(n: i64) -> str:\n    s = \"\"\n    for i in range(n):\n        s += str(i)\n    return s\n",
    ),
    (
        "03_borrowed_param",
        "def f(p: P) -> i64:\n    return len(p.xs) + len(p.name)\n",
    ),
    ("04_return_param", "def f(p: P) -> P:\n    return p\n"),
    (
        "05_field_read_kept",
        "def f(p: P) -> str:\n    s = p.name\n    return s\n",
    ),
    (
        "06_store_last_use",
        "def f(s: str) -> P:\n    xs = [1, 2]\n    return P(s, xs)\n",
    ),
    (
        "07_stack_struct",
        "def f(s: str) -> i64:\n    p = P(s, [1])\n    p.rename(\"x\")\n    return len(p.name)\n",
    ),
    (
        "08_list_items",
        "def f(ps: list[P]) -> i64:\n    n = 0\n    for i in range(len(ps)):\n        n += len(ps[i].xs)\n    return n\n",
    ),
    (
        "09_enum_tree",
        "def f(t: T) -> i64:\n    match t:\n        case Leaf(s):\n            return len(s)\n        case Node(a, b):\n            return f(a) + f(b)\n",
    ),
    (
        "10_alias_and_mutate",
        "def f(p: P) -> P:\n    q = p\n    q.xs.append(3)\n    r = P(q.name, q.xs)\n    return r\n",
    ),
];

fn optimized(text: &str) -> Program {
    let source = Source::new("t.scep", text);
    let module = parse(lex(&source).unwrap()).unwrap();
    let checked = check(&module).unwrap_or_else(|e| panic!("{:?}", e.diagnostics));
    let mut p = lower(&module, &checked);
    optimize(&mut p).unwrap_or_else(|e| panic!("{e:#?}"));
    p
}

/// The dump of function `f` only.
fn dump_f(p: &Program) -> String {
    let text = p.dump();
    let start = text.find("fn f(").expect("f is in the dump");
    let end = text[start..]
        .find("\n}\n")
        .map_or(text.len(), |e| start + e + 3);
    text[start..end].to_string()
}

#[test]
fn memory_pass_snapshots() {
    for (name, func) in CASES {
        let text = format!("{PRELUDE}\n{func}\ndef main():\n    print(1)\n");
        let base = optimized(&text);
        let mut layer1 = base.clone();
        insert_rc(&mut layer1);
        validate(&layer1).unwrap_or_else(|e| panic!("{name} layer 1: {e:#?}"));
        let mut layer2 = base.clone();
        atom_economy(&mut layer2, true);
        validate(&layer2).unwrap_or_else(|e| panic!("{name} layer 2: {e:#?}"));
        let shown = format!(
            "{func}\n--- optimized ---\n{}\n--- layer 1: insert_rc ---\n{}\n--- layer 2: atom_economy ---\n{}",
            dump_f(&base),
            dump_f(&layer1),
            dump_f(&layer2)
        );
        insta::assert_snapshot!(name, shown);
    }
}

/// A text (or a tensor) at the top level that functions read: while it changes, it has one reference, so nothing is copied.
#[test]
fn what_functions_read_can_change_in_its_place() {
    let text = "def f() -> i64:\n    return len(s)\n\n\ns = \"a\"\nfor i in range(3):\n    s += \"b\"\nprint(f())\n";
    let mut program = optimized(text);
    atom_economy(&mut program, true);
    let shown = program.dump();
    let main = &shown[shown.find("fn main").unwrap()..];
    let (name, change) = ("s", "append");
    let lines: Vec<&str> = main.lines().map(str::trim).collect();
    let at = lines
        .iter()
        .position(|l| l.contains(change))
        .unwrap_or_else(|| panic!("{main}"));
    let global = format!("global {name} = ");
    assert!(
        lines[..at]
            .iter()
            .rev()
            .take(4)
            .any(|l| l.starts_with(&global)),
        "{name}: {main}"
    );
    assert!(
        lines[at..].iter().take(6).any(|l| l.starts_with(&global)),
        "{name}: {main}"
    );
}
