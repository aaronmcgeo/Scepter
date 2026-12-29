//! `scepter fmt` (DQ-61). The rules, one by one, and then properties that must hold for every program
//! in the repository: the tree stays the same, formatting twice changes nothing, and the result does
//! not depend on the white space of the input.

use std::fs;
use std::path::{Path, PathBuf};

use scepter_syntax::dump::dump_ast;
use scepter_syntax::fmt::{FmtError, WIDTH, format};
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;
use scepter_syntax::tokens::TokenKind as K;

fn fmt(text: &str) -> String {
    match format(&Source::new("t.scep", text)) {
        Ok(out) => out,
        Err(e) => panic!("not formatted: {e:?}\n{text}"),
    }
}

/// `input` becomes `want`, and `want` stays as it is.
#[track_caller]
fn check(input: &str, want: &str) {
    assert_eq!(fmt(input), want);
    assert_eq!(fmt(want), want, "the second time");
}

/// The same for the body of a function.
#[track_caller]
fn check_body(input: &str, want: &str) {
    let wrap = |text: &str| {
        let lines = text
            .lines()
            .map(|l| format!("    {l}").trim_end().to_string());
        format!("def main():\n{}\n", lines.collect::<Vec<_>>().join("\n"))
    };
    check(&wrap(input), &wrap(want));
}

// ---- spaces ----

#[test]
fn operators_get_spaces_and_signs_do_not() {
    check_body("x=1+2*3-4", "x = 1 + 2 * 3 - 4");
    check_body("y = - x ** - 2", "y = -x ** -2");
    check_body("return - 1", "return -1");
    check_body(
        "z = a - - b if not  c else ~ d",
        "z = a - -b if not c else ~d",
    );
    check_body("x+=1\ny  //=  2", "x += 1\ny //= 2");
    check_body("y = x|>f|>g(2)", "y = x |> f |> g(2)");
    check_body("y = a@b.transpose( 0,1 )", "y = a @ b.transpose(0, 1)");
}

#[test]
fn brackets_commas_colons_and_dots() {
    check_body("f ( a , b ) [ 0 ] . c ( )", "f(a, b)[0].c()");
    check_body("p = Point( x = 1.0 , y = 2.0 )", "p = Point(x=1.0, y=2.0)");
    check_body("xs :list[ i64 ]=[ 1,2 , 3 ]", "xs: list[i64] = [1, 2, 3]");
    check_body("y = 2*( a+b )", "y = 2 * (a + b)");
    check(
        "def f( x:Tensor[f32,* S ,?] )->Tensor[f32,?] :\n    return x\n",
        "def f(x: Tensor[f32, *S, ?]) -> Tensor[f32, ?]:\n    return x\n",
    );
}

#[test]
fn slices_have_no_spaces() {
    check_body(
        "x = a[ 1 : n + 1 ]\ny = a[ : , ::2 ]\nz = a[ i : -1 ]",
        "x = a[1:n + 1]\ny = a[:, ::2]\nz = a[i:-1]",
    );
    // One part with a comma is another index than one without.
    check_body("d[ 1 , ] = f( 2 , )", "d[1,] = f(\n    2,\n)");
    check(
        "from python import numpy  as  np , json\n",
        "from python import numpy as np, json\n",
    );
}

#[test]
fn a_decorator_stays_with_its_definition() {
    check(
        "x: i64 = 1\n## Text\n@ export\n\n\ndef f():\n    y = a@b\n@export\nstruct P:\n    x: i64\n",
        "x: i64 = 1\n\n\n## Text\n@export\ndef f():\n    y = a @ b\n\n\n@export\nstruct P:\n    x: i64\n",
    );
}

#[test]
fn numbers_strings_and_parentheses_stay_as_written() {
    let text = "x = ((0xFF + 1_000)) * 1e-3f32 + len(r\"a\\b  c\")";
    check_body(text, text);
}

// ---- indentation, blank lines, comments ----

#[test]
fn blocks_are_indented_by_four() {
    check(
        "def f():\n  if a:\n       b()\n  else:\n     c()\n",
        "def f():\n    if a:\n        b()\n    else:\n        c()\n",
    );
}

#[test]
fn definitions_have_two_blank_lines_and_methods_one() {
    check(
        "import a\nfrom b import c\ndef f():\n\n\n    pass\n\n\n\n    pass\nstruct S:\n    x: i64\n    def g(self):\n        pass\n    def h(self):\n        pass\nN: i64 = 1\nM: i64 = 2\n",
        "import a\nfrom b import c\n\n\ndef f():\n    pass\n\n    pass\n\n\nstruct S:\n    x: i64\n\n    def g(self):\n        pass\n\n    def h(self):\n        pass\n\n\nN: i64 = 1\nM: i64 = 2\n",
    );
}

#[test]
fn a_statement_at_the_top_level_stays_together() {
    let text = "if a:\n    b()\nelif c:\n    d()\nelse:\n    e()\n\n\ntry:\n    f()\n# In that case\nexcept PyError:\n    g()\n\n\nh()\n";
    check(text, text);
    for text in [
        "if a:\n    b()\n\n\nelse:\n    c()\n",
        "if a:\n    b()\n# d\n\nelse:\n    c()\n",
        "if a:\n    b()\n\n# d\n\n\n# e\nelse:\n    c()\n",
    ] {
        let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
        check(text, &(lines.join("\n") + "\n"));
    }
}

#[test]
fn a_comment_directly_above_a_definition_stays_with_it() {
    check(
        "# File.\n\n## Doc.\n## More.\ndef f():\n    pass\n# Of g.\ndef g():\n    pass\n",
        "# File.\n\n\n## Doc.\n## More.\ndef f():\n    pass\n\n\n# Of g.\ndef g():\n    pass\n",
    );
}

#[test]
fn comments_keep_their_block() {
    check(
        "def f():\n  if a:\n    b()\n    # in the if\n  # in f\n# outside\n",
        "def f():\n    if a:\n        b()\n        # in the if\n    # in f\n\n\n# outside\n",
    );
    check(
        "def f(): # why\n  # first\n  a()      # aligned\n",
        "def f():  # why\n    # first\n    a()  # aligned\n",
    );
}

#[test]
fn a_comment_gets_a_space_after_its_sign() {
    check("#note   \n##doc\n#!x\n#\n", "# note\n##doc\n#!x\n#\n");
}

#[test]
fn files_end_with_one_line_end() {
    check("", "");
    check("\n\n", "");
    check("N: i64 = 1", "N: i64 = 1\n");
    check("\n\nN: i64 = 1\n\n\n", "N: i64 = 1\n");
}

// ---- long lines ----

#[test]
fn long_calls_break_in_two_steps() {
    let args = |n: usize| {
        let names: Vec<String> = (0..n).map(|i| format!("argument_{i}")).collect();
        names
    };
    // The arguments fit on a line of their own ...
    let one = args(7).join(", ");
    check_body(
        &format!("some_function({one})"),
        &format!("some_function(\n    {one}\n)"),
    );
    // ... or each gets one, with a comma after the last.
    let many = args(9);
    check_body(
        &format!("some_function({})", many.join(", ")),
        &format!("some_function(\n    {},\n)", many.join(",\n    ")),
    );
}

#[test]
fn a_comma_after_the_last_item_keeps_one_item_per_line() {
    check_body("x = [1, 2,]", "x = [\n    1,\n    2,\n]");
    check_body("x = [\n  1,\n  2]", "x = [1, 2]");
}

#[test]
fn types_and_payloads_never_get_a_last_comma() {
    let long = "a_module_with_a_long_name.AndATypeWithALongName";
    let types = [long; 3].join(", ");
    let each = [long; 3].join(",\n        ");
    check(
        &format!("enum E:\n    A({types})\n"),
        &format!("enum E:\n    A(\n        {each}\n    )\n"),
    );
    check(
        &format!("struct S:\n    x: dict[{types}]\n"),
        &format!("struct S:\n    x: dict[\n        {each}\n    ]\n"),
    );
}

#[test]
fn expressions_break_before_their_loosest_operator() {
    let (a, b) = ("a".repeat(45), "b".repeat(45));
    check_body(
        &format!("x = ({a} * 2 + {b} * 3 + 4)"),
        &format!("x = (\n    {a} * 2\n    + {b} * 3\n    + 4\n)"),
    );
}

#[test]
fn a_long_line_breaks_at_its_last_bracket_that_helps() {
    let (a, b) = ("a".repeat(40), "b".repeat(60));
    check_body(
        &format!("x = f({a}).g({b})"),
        &format!("x = f({a}).g(\n    {b}\n)"),
    );
    // Not inside `.mean(-1)`, and never in the return type.
    let c = "c".repeat(80);
    check_body(
        &format!("x = function({c}).mean(-1)"),
        &format!("x = function(\n    {c}\n).mean(-1)"),
    );
    check(
        &format!("def f({c}: i64) -> Tensor[f32, A, B]:\n    pass\n"),
        &format!("def f(\n    {c}: i64\n) -> Tensor[f32, A, B]:\n    pass\n"),
    );
}

#[test]
fn comments_inside_brackets_stay() {
    check_body(
        "x = f( # the call\n a, # first\n # above b\n b # second\n # end\n )",
        "x = f(  # the call\n    a,  # first\n    # above b\n    b,  # second\n    # end\n)",
    );
    check_body(
        "x = (a + # one\n b)",
        "x = (\n    a\n    +  # one\n    b\n)",
    );
    check_body("f( # nothing\n)", "f(  # nothing\n)");
    // A comment above an item does not break the item.
    check_body(
        "f(a
 # why
 , 2 * 3)",
        "f(
    a,
    # why
    2 * 3,
)",
    );
}

#[test]
fn a_file_with_an_error_is_refused() {
    let broken = format(&Source::new("t.scep", "def f(:\n    pass\n"));
    assert!(matches!(broken, Err(FmtError::Syntax(_))));
}

// ---- every program of the repository ----

/// Some programs are nested as deeply as the parser allows: give them the stack that the compiler has.
fn with_stack(test: fn()) {
    let thread = std::thread::Builder::new().stack_size(256 * 1024 * 1024);
    let result = thread.spawn(test).expect("a thread").join();
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "scep") {
            out.push(path);
        }
    }
}

/// The programs without syntax errors: name and text.
fn programs() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = Vec::new();
    for dir in ["examples", "stdlib", "tests", "bench"] {
        collect(&root.join(dir), &mut paths);
    }
    paths.sort();
    let read = |p: &PathBuf| {
        let text = fs::read_to_string(p).ok()?.replace("\r\n", "\n");
        let tokens = lex(&Source::new("t.scep", &text)).ok()?;
        parse(tokens).ok()?;
        Some((p.display().to_string(), text))
    };
    let all: Vec<_> = paths.iter().filter_map(read).collect();
    assert!(all.len() > 400, "only {} programs", all.len());
    all
}

fn tree(text: &str) -> String {
    let tokens = lex(&Source::new("t.scep", text)).expect("lexes");
    dump_ast(&parse(tokens).expect("parses"))
}

#[test]
fn the_tree_stays_the_same_and_twice_is_once() {
    with_stack(|| {
        for (name, text) in programs() {
            let once = fmt(&text);
            assert!(tree(&text) == tree(&once), "{name}: another program");
            assert_eq!(fmt(&once), once, "{name}: the second time");
            assert!(
                !once.lines().any(|l| l.ends_with(' ')),
                "{name}: a space at the end"
            );
        }
    });
}

#[test]
fn only_what_cannot_break_is_too_long() {
    with_stack(|| {
        for (name, text) in programs() {
            for line in fmt(&text).lines() {
                let code = line.split("  #").next().unwrap_or(line);
                let deep = code.len() - code.trim_start().len() > WIDTH / 2;
                if deep || code.chars().count() <= WIDTH || code.trim_start().starts_with('#') {
                    continue;
                }
                // A line of an exploded bracket is one item, and a string cannot be split.
                let calls = code.matches(['(', '[']).count();
                assert!(calls <= 1 || code.contains('"'), "{name}: {line}");
            }
        }
    });
}

/// A tiny xorshift generator, so that the test is reproducible.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// The same program with other white space: blocks indented by `width`, more or fewer spaces between
/// tokens, line breaks inside brackets, and (`notes`) comments there.
fn scramble(text: &str, width: usize, notes: bool, rng: &mut Rng) -> String {
    let source = Source::new("t.scep", text);
    let chars = source.chars();
    let (mut out, mut end, mut depth, mut before) = (String::new(), 0, 0, K::NEWLINE);
    for t in lex(&source).expect("lexes") {
        if matches!(t.kind, K::NEWLINE | K::INDENT | K::DEDENT) {
            continue;
        }
        let gap: String = chars[end..t.span.start].iter().collect();
        let closed = matches!(t.kind, K::RPAREN | K::RBRACKET);
        let loose = |k| {
            matches!(
                k,
                K::LPAREN | K::RPAREN | K::LBRACKET | K::RBRACKET | K::COMMA
            )
        };
        if gap.contains('#') || gap.contains('\n') && depth == 0 {
            for (i, line) in gap.split('\n').enumerate() {
                let code = line.trim_start_matches(' ');
                let spaces = line.len() - code.len();
                let wanted = if i == 0 { spaces } else { spaces / 4 * width };
                out.push_str(if i == 0 { "" } else { "\n" });
                out.push_str(&" ".repeat(wanted));
                out.push_str(code);
            }
        } else if depth > 0 && rng.below(4) == 0 {
            if notes && rng.below(2) == 0 {
                out.push_str(["#a note", "  # another", "\n  ## three"][rng.below(3)]);
            }
            out.push('\n');
            out.push_str(&" ".repeat(rng.below(9)));
        } else if end > 0 {
            let least = usize::from(!loose(t.kind) && !loose(before));
            out.push_str(&" ".repeat(least + rng.below(3)));
        }
        depth += i32::from(matches!(t.kind, K::LPAREN | K::LBRACKET)) - i32::from(closed);
        out.push_str(&t.text);
        (end, before) = (t.span.end, t.kind);
    }
    out
}

#[test]
fn the_result_does_not_depend_on_the_white_space_of_the_input() {
    with_stack(|| {
        let mut rng = Rng(0x5eed_0061);
        for (name, text) in programs() {
            let want = fmt(&text);
            for width in [1, 2, 7] {
                let input = scramble(&want, width, false, &mut rng);
                assert!(
                    fmt(&input) == want,
                    "{name}, from:\n{input}\ngot:\n{}",
                    fmt(&input)
                );
            }
        }
    });
}

#[test]
fn comments_anywhere_in_a_bracket_survive() {
    with_stack(|| {
        let mut rng = Rng(0x5eed_0062);
        for (name, text) in programs() {
            for _ in 0..3 {
                let input = scramble(&fmt(&text), 4, true, &mut rng);
                let once = fmt(&input);
                assert!(tree(&input) == tree(&once), "{name}: another program");
                let twice = fmt(&once);
                assert_eq!(
                    twice, once,
                    "{name}, from:
{input}"
                );
            }
        }
    });
}

#[test]
fn statements_beside_a_main_are_formatted_too() {
    let text = "print( 1 )\n\n\ndef main():\n    pass\n";
    check(text, &text.replace("( 1 )", "(1)"));
}
