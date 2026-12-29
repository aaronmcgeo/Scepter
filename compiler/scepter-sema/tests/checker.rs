//! Focused checker tests: one rule per test. (The corpus test compares whole diagnostics with the
//! prototype; these say what each rule is for.)

use scepter_sema::{CallKind, Checked, Type, check};
use scepter_syntax::ast::{ExprKind, Item, StmtKind};
use scepter_syntax::lexer::lex;
use scepter_syntax::modules::{SourceMap, load_program};
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

fn run(text: &str) -> Result<Checked, Vec<&'static str>> {
    let module = parse(lex(&Source::new("t.scep", text)).unwrap()).expect("parses");
    check(&module).map_err(|e| e.diagnostics.iter().map(|d| d.code).collect())
}

/// Wrap statements in `def main():`.
fn in_main(body: &str) -> String {
    let body: String = body
        .trim_matches('\n')
        .split('\n')
        .map(|l| format!("    {l}\n"))
        .collect();
    format!("def main():\n{body}")
}

fn ok(text: &str) -> Checked {
    run(text).unwrap_or_else(|codes| panic!("expected success, got {codes:?} for:\n{text}"))
}

fn codes(text: &str) -> Vec<&'static str> {
    match run(text) {
        Ok(_) => panic!("expected errors for:\n{text}"),
        Err(c) => c,
    }
}

fn main_codes(body: &str) -> Vec<&'static str> {
    codes(&in_main(body))
}

fn main_ok(body: &str) -> Checked {
    ok(&in_main(body))
}

/// The type of the value of the first assignment in `main`.
fn type_of_first_assignment(body: &str) -> String {
    let text = in_main(body);
    let module = parse(lex(&Source::new("t.scep", &text)).unwrap()).unwrap();
    let checked = check(&module).unwrap_or_else(|e| panic!("{:?}", e.diagnostics));
    let Item::Func(f) = &module.items[0] else {
        panic!()
    };
    let StmtKind::Assign { value, .. } = &f.body[0].kind else {
        panic!("not an assignment")
    };
    checked.ty(value).to_string()
}

// ---- literals take the type they are used as ----

#[test]
fn an_unsuffixed_literal_adapts_to_the_expected_type() {
    assert_eq!(type_of_first_assignment("x = 1"), "i64");
    assert_eq!(type_of_first_assignment("x = 1.5"), "f64");
    main_ok("x: u8 = 200\ny: f32 = 1\nz: f64 = 2");
}

#[test]
fn a_literal_adapts_to_the_other_operand() {
    main_ok("a: u8 = 5\nb = a + 1\nc = 2 * a");
    assert_eq!(type_of_first_assignment("x: f32 = 1.0\ny = x * 2"), "f32");
}

#[test]
fn suffixes_decide_the_type() {
    ok("def main():\n    x = 10u8\n    y = 1.5f32\n    print(x)\n    print(y)\n");
}

#[test]
fn literals_must_fit() {
    assert_eq!(main_codes("x: u8 = 256"), ["E0410"]);
    assert_eq!(main_codes("x: i8 = -129"), ["E0410"]);
    main_ok("x: i8 = -128");
    assert_eq!(main_codes("x: u8 = -1"), ["E0410"]); // a negative literal does not fit an unsigned type
    assert_eq!(main_codes("a: u8 = 1\nb = -a"), ["E0407"]); // unary minus on an unsigned value
}

#[test]
fn there_is_no_implicit_conversion() {
    assert_eq!(main_codes("a = 1\nb = 2.0\nc = a + b"), ["E0401"]);
    assert_eq!(main_codes("a: i32 = 1\nb: i64 = a"), ["E0401"]);
    assert_eq!(main_codes("x: f64 = 3 / 2.0\ny: i64 = x"), ["E0401"]);
}

#[test]
fn division_rules() {
    assert_eq!(main_codes("x = 7 / 2"), ["E0407"]); // `/` is for floats only
    main_ok("x = 7 // 2\ny = 7.0 / 2.0\nz = 7 % 2");
}

// ---- names and scopes ----

#[test]
fn undefined_names_get_a_suggestion() {
    let text = in_main("total = 1\nprint(totl)");
    let module = parse(lex(&Source::new("t.scep", &text)).unwrap()).unwrap();
    let err = check(&module).unwrap_err();
    assert_eq!(err.diagnostics[0].code, "E0301");
    assert_eq!(err.diagnostics[0].help, "did you mean `total`?");
}

#[test]
fn a_variable_lives_to_the_end_of_its_block_only() {
    main_ok("if True:\n    a = 1\n    print(a)");
    assert_eq!(main_codes("if True:\n    a = 1\nprint(a)"), ["E0301"]);
}

#[test]
fn shadowing_is_an_error() {
    assert_eq!(main_codes("x = 1\nif True:\n    x: i64 = 2"), ["E0302"]);
    assert_eq!(
        main_codes("for i in range(3):\n    for i in range(3):\n        pass"),
        ["E0302"]
    );
    // Sibling blocks may reuse a name.
    main_ok("for i in range(3):\n    pass\nfor i in range(3):\n    pass");
}

#[test]
fn duplicate_and_builtin_names() {
    assert_eq!(
        codes("def f():\n    pass\ndef f():\n    pass\ndef main():\n    pass\n"),
        ["E0302"]
    );
    assert_eq!(
        codes("def print():\n    pass\ndef main():\n    pass\n"),
        ["E0302"]
    );
    assert_eq!(
        codes("struct list:\n    x: i64\ndef main():\n    pass\n"),
        ["E0302"]
    );
}

#[test]
fn constants_cannot_be_assigned() {
    assert_eq!(codes("N: i64 = 5\ndef main():\n    N = 6\n"), ["E0413"]);
    assert_eq!(codes("N: i64 = 5\ndef main():\n    N += 1\n"), ["E0413"]);
    ok("N: i64 = 5\ndef main():\n    print(N + 1)\n");
}

#[test]
fn calling_a_constant_is_an_error() {
    assert_eq!(
        codes("N: i64 = 5\ndef main():\n    print(N(3))\n"),
        ["E0409"]
    );
}

#[test]
fn main_is_required_and_takes_nothing() {
    assert_eq!(codes("def f():\n    pass\n"), ["E0304"]);
    assert_eq!(codes("def main(x: i64):\n    pass\n"), ["E0402"]);
    assert_eq!(codes("def main() -> i64:\n    return 1\n"), ["E0402"]);
}

#[test]
fn break_and_continue_need_a_loop() {
    assert_eq!(main_codes("break"), ["E0305"]);
    main_ok("while True:\n    break");
}

#[test]
fn unknown_types() {
    assert_eq!(
        codes("def f(x: strr):\n    pass\ndef main():\n    pass\n"),
        ["E0303"]
    );
    assert_eq!(
        codes("def f(x: list):\n    pass\ndef main():\n    pass\n"),
        ["E0303"]
    );
}

// ---- conditions, returns ----

#[test]
fn conditions_must_be_bool() {
    assert_eq!(main_codes("x = 1\nif x:\n    pass"), ["E0408"]);
    assert_eq!(main_codes("x = 1\nwhile x:\n    pass"), ["E0408"]);
    assert_eq!(main_codes("x = 1 and True"), ["E0408"]);
}

#[test]
fn return_types_and_paths() {
    assert_eq!(
        codes("def f() -> i64:\n    return 1.5\ndef main():\n    pass\n"),
        ["E0403"]
    );
    assert_eq!(
        codes("def f() -> i64:\n    pass\ndef main():\n    pass\n"),
        ["E0411"]
    );
    assert_eq!(
        codes("def f():\n    return 1\ndef main():\n    pass\n"),
        ["E0403"]
    );
    ok(
        "def f(x: bool) -> i64:\n    if x:\n        return 1\n    else:\n        return 2\ndef main():\n    pass\n",
    );
    assert_eq!(
        codes("def f(x: bool) -> i64:\n    if x:\n        return 1\ndef main():\n    pass\n"),
        ["E0411"]
    );
}

// ---- calls ----

#[test]
fn arguments_are_checked() {
    let f = "def f(a: i64, b: f64) -> i64:\n    return a\n";
    assert_eq!(codes(&format!("{f}def main():\n    f(1)\n")), ["E0402"]);
    assert_eq!(
        codes(&format!("{f}def main():\n    f(1, 2, 3)\n")),
        ["E0402"]
    );
    assert_eq!(
        codes(&format!("{f}def main():\n    f(1.5, 2.0)\n")),
        ["E0401"]
    );
    ok(&format!("{f}def main():\n    f(1, 2)\n"));
}

#[test]
fn a_call_records_how_it_was_resolved() {
    let c = main_ok("print(len([1, 2, 3]))");
    assert!(
        c.calls
            .values()
            .any(|k| *k == CallKind::Builtin("len".into()))
    );
    assert!(
        c.calls
            .values()
            .any(|k| *k == CallKind::Builtin("print".into()))
    );
}

// ---- structs ----

const POINT: &str = "struct P:\n    x: f64\n    y: f64 = 0.0\n\n    def len2(self) -> f64:\n        return self.x * self.x + self.y * self.y\n\n";

#[test]
fn constructing_structs() {
    ok(&format!(
        "{POINT}def main():\n    p = P(1.0)\n    q = P(x=1.0, y=2.0)\n    print(p.len2() + q.x)\n"
    ));
    assert_eq!(
        codes(&format!("{POINT}def main():\n    p = P()\n")),
        ["E0414"]
    );
    assert_eq!(
        codes(&format!("{POINT}def main():\n    p = P(1.0, 2.0, 3.0)\n")),
        ["E0402"]
    );
    assert_eq!(
        codes(&format!("{POINT}def main():\n    p = P(z=1.0)\n")),
        ["E0404"]
    );
    // An integer literal adapts to an f64 field, but a typed integer does not.
    ok(&format!("{POINT}def main():\n    p = P(1)\n"));
    assert_eq!(
        codes(&format!("{POINT}def main():\n    n = 1\n    p = P(n)\n")),
        ["E0401"]
    );
}

#[test]
fn fields_and_methods() {
    assert_eq!(
        codes(&format!(
            "{POINT}def main():\n    p = P(1.0)\n    print(p.z)\n"
        )),
        ["E0404"]
    );
    assert_eq!(
        codes(&format!(
            "{POINT}def main():\n    p = P(1.0)\n    p.nope()\n"
        )),
        ["E0404"]
    );
    assert_eq!(
        codes(&format!(
            "{POINT}def main():\n    p = P(1.0)\n    print(p.len2)\n"
        )),
        ["E0404"]
    );
    ok(&format!(
        "{POINT}def main():\n    p = P(1.0)\n    p.x = 2.0\n    p.y += 1.0\n"
    ));
}

#[test]
fn methods_must_take_self() {
    assert_eq!(
        codes("struct S:\n    x: i64\n    def f(a: i64):\n        pass\ndef main():\n    pass\n"),
        ["E0402"]
    );
}

// ---- enums, Option, Result and match ----

const SHAPE: &str = "enum Shape:\n    Circle(f64)\n    Rect(f64, f64)\n    Empty\n\n";

#[test]
fn enum_values_and_exhaustive_match() {
    ok(&format!(
        "{SHAPE}def area(s: Shape) -> f64:\n    match s:\n        case Circle(r):\n            return r\n        case Rect(w, h):\n            return w * h\n        case Empty:\n            return 0.0\ndef main():\n    print(area(Shape.Circle(1.0)))\n    print(area(Shape.Empty))\n"
    ));
}

#[test]
fn a_match_must_cover_every_variant() {
    let src = format!(
        "{SHAPE}def f(s: Shape) -> i64:\n    match s:\n        case Circle(r):\n            return 1\n        case Empty:\n            return 3\ndef main():\n    pass\n"
    );
    let module = parse(lex(&Source::new("t.scep", &src)).unwrap()).unwrap();
    let err = check(&module).unwrap_err();
    assert_eq!(err.diagnostics.len(), 1, "one mistake, one error");
    assert_eq!(err.diagnostics[0].code, "E0405");
    assert_eq!(err.diagnostics[0].label, "missing: Rect");
    assert_eq!(
        err.diagnostics[0].help,
        "add `case Rect(_, _):`, or a `case _:`"
    );
}

#[test]
fn match_on_numbers_needs_a_catch_all() {
    assert_eq!(
        main_codes("x = 1\nmatch x:\n    case 1:\n        pass"),
        ["E0405"]
    );
    main_ok("x = 1\nmatch x:\n    case 1:\n        pass\n    case _:\n        pass");
}

#[test]
fn match_on_bool() {
    main_ok("match True:\n    case True:\n        pass\n    case False:\n        pass");
    assert_eq!(
        main_codes("match True:\n    case True:\n        pass"),
        ["E0405"]
    );
}

#[test]
fn patterns_must_fit() {
    assert_eq!(
        main_codes("x = 1\nmatch x:\n    case \"a\":\n        pass\n    case _:\n        pass"),
        ["E0412"]
    );
    assert_eq!(
        codes(&format!(
            "{SHAPE}def main():\n    s = Shape.Empty\n    match s:\n        case Circle(a, b):\n            pass\n        case _:\n            pass\n"
        )),
        ["E0412"]
    );
    assert_eq!(
        codes(&format!(
            "{SHAPE}def main():\n    s = Shape.Empty\n    match s:\n        case Trianle(a):\n            pass\n        case _:\n            pass\n"
        )),
        ["E0404"]
    );
}

#[test]
fn option_and_result_need_a_type_to_be_inferred() {
    main_ok("x: Option[i64] = Nothing\ny: Option[i64] = Some(3)\nz = Some(1.5)");
    assert_eq!(main_codes("x = Nothing"), ["E0406"]);
    assert_eq!(main_codes("x = []"), ["E0406"]);
    assert_eq!(main_codes("x = Ok(1)"), ["E0406"]);
    main_ok("x: Result[i64, str] = Ok(1)\ny: Result[i64, str] = Err(\"no\")");
}

#[test]
fn match_on_option_and_result() {
    main_ok(
        "x: Option[i64] = Some(3)\nmatch x:\n    case Some(v):\n        print(v)\n    case Nothing:\n        print(0)",
    );
    main_ok(
        "r: Result[i64, str] = Ok(1)\nmatch r:\n    case Ok(v):\n        print(v)\n    case Err(e):\n        print(e)",
    );
    assert_eq!(
        main_codes("x: Option[i64] = Some(3)\nmatch x:\n    case Some(v):\n        print(v)"),
        ["E0405"]
    );
}

// ---- lists ----

#[test]
fn lists() {
    main_ok(
        "xs = [1, 2, 3]\nxs.append(4)\nxs[0] = 5\nprint(xs[1] + len(xs))\nys: list[f64] = []\nys.append(1)",
    );
    assert_eq!(main_codes("xs = [1, 2.0]"), ["E0401"]);
    assert_eq!(main_codes("xs = [1, 2]\nxs.append(\"a\")"), ["E0401"]);
    assert_eq!(main_codes("xs = [1, 2]\nprint(xs[1.0])"), ["E0401"]);
    assert_eq!(main_codes("x = 1\nprint(x[0])"), ["E0407"]);
}

#[test]
fn for_loops() {
    main_ok(
        "for i in range(3):\n    print(i)\nfor i in range(1, 10, 2):\n    print(i)\nfor x in [1.5, 2.5]:\n    print(x)",
    );
    assert_eq!(main_codes("for x in 3:\n    pass"), ["E0407"]);
    assert_eq!(main_codes("for i in range():\n    pass"), ["E0402"]);
    assert_eq!(
        main_codes("n = 3.0\nfor i in range(n):\n    pass"),
        ["E0401"]
    );
    assert_eq!(main_codes("x = range(3)"), ["E0409"]);
}

// ---- operators ----

#[test]
fn operators_on_types() {
    assert_eq!(main_codes("x = True + False"), ["E0407"]);
    assert_eq!(main_codes("x = \"a\" - \"b\""), ["E0407"]);
    assert_eq!(main_codes("x = 1.5 << 2"), ["E0407"]);
    assert_eq!(main_codes("x = ~1.5"), ["E0407"]);
    main_ok("x = \"a\" + \"b\"\ny = \"a\" < \"b\"\nz = 5 & 3 | 1 ^ 2 << 1 >> 1\nw = 2 ** 3");
}

#[test]
fn the_ternary_needs_matching_branches() {
    main_ok("x = 1 if True else 2\ny: f64 = 1 if True else 2.5");
    assert_eq!(main_codes("x = 1 if True else \"a\""), ["E0401"]);
    assert_eq!(main_codes("x = 1 if 5 else 2"), ["E0408"]);
}

#[test]
fn error_types_do_not_cascade() {
    // `nope` is undefined; the arithmetic and the assignment on top of it are not reported again.
    assert_eq!(
        main_codes("x = nope + 1\ny: i64 = x * 2\nz: str = y"),
        ["E0301", "E0401"]
    );
}

// ---- the AI syntax is checked but not executed ----

#[test]
fn tensor_types() {
    ok(
        "def f(a: Tensor[f32, 2, 3], b: Tensor[f32, 3, 4]) -> Tensor[f32, 2, 4]:\n    return a @ b\ndef main():\n    pass\n",
    );
    assert_eq!(
        codes(
            "def f(a: Tensor[f32, 2, 3], b: Tensor[f32, 4, 4]) -> Tensor[f32, 2, 4]:\n    return a @ b\ndef main():\n    pass\n"
        ),
        ["E0417"]
    );
    assert_eq!(
        codes("def f(a: Tensor[str]):\n    pass\ndef main():\n    pass\n"),
        ["E0303"]
    );
}

#[test]
fn grad_returns_a_function_value() {
    let c = ok("def sq(x: f64) -> f64:\n    return x * x\ndef main():\n    g = grad(sq)\n");
    assert!(c.types.iter().any(|t| matches!(t, Type::Grad { .. })));
    assert_eq!(codes("def main():\n    g = grad(3)\n"), ["E0401"]);
}

// ---- tables for the lowering ----

#[test]
fn the_type_table_records_expression_types() {
    let text = in_main(
        "xs = [1, 2]
for x in xs:
    y = x * 2",
    );
    let module = parse(lex(&Source::new("t.scep", &text)).unwrap()).unwrap();
    let checked = check(&module).unwrap();
    let mut seen = Vec::new();
    scepter_syntax::ast::walk_exprs(&module, &mut |e| {
        if matches!(e.kind, ExprKind::Binary { .. }) {
            seen.push(checked.ty(e).to_string());
        }
    });
    assert_eq!(seen, ["i64"]);
}

// ---- what Python sees (DQ-77) ----

#[test]
fn exports_need_no_main_and_programs_do() {
    let c = ok(
        "@export\ndef f(x: list[f64], t: Tensor[f32, N, 3]) -> Option[str]:\n    return Nothing\n",
    );
    assert!(!c.has_main);
    assert!(ok("@export\ndef f():\n    pass\n\n\ndef main():\n    f()\n").has_main);
    assert_eq!(codes("def f():\n    pass\n"), ["E0304"]);
}

#[test]
fn only_types_that_python_knows_can_be_exported() {
    let hidden = "struct Hidden:\n    x: i64\n\n\nenum E:\n    A\n\n\n";
    for signature in [
        "x: Hidden",
        "x: E",
        "x: list[Hidden]",
        "x: set[i64]",
        "x: Option[Option[i64]]",
        "x: Tensor[packed, N]",
        "x: Result[i64, str]",
        "x: None",
    ] {
        let text = format!("{hidden}@export\ndef f({signature}):\n    pass\n");
        assert_eq!(codes(&text), ["E0310"], "{signature}");
    }
    let result = format!("{hidden}@export\ndef f() -> Hidden:\n    return Hidden(1)\n");
    assert_eq!(codes(&result), ["E0310"]);
    ok(&format!(
        "{hidden}@export\ndef f() -> set[i64]:\n    s: set[i64] = set()\n    return s\n"
    ));
}

#[test]
fn exported_structs_are_checked_with_their_methods() {
    ok("@export\nstruct P:\n    x: i64\n\n    def next(self) -> P:\n        return P(self.x)\n");
    let hidden = "struct Hidden:\n    x: i64\n\n\n";
    let field = format!("{hidden}@export\nstruct P:\n    h: Hidden\n");
    assert_eq!(codes(&field), ["E0310"]);
    let method = |name: &str| {
        format!(
            "{hidden}@export\nstruct P:\n    x: i64\n\n    def {name}(self, h: Hidden):\n        pass\n"
        )
    };
    assert_eq!(codes(&method("take")), ["E0310"]);
    ok(&method("_take"));
}

#[test]
fn decorators_that_are_wrong() {
    for text in [
        "@nothing\ndef main():\n    pass\n",
        "@export\ndef main():\n    pass\n",
        "@export(1)\ndef f():\n    pass\n",
        "@export\n@export\ndef f():\n    pass\n",
    ] {
        assert_eq!(codes(text), ["E0310"], "{text}");
    }
}

// ---- statements at the top level (DQ-75) ----

#[test]
fn functions_read_the_variables_of_the_program() {
    let c = ok("def f() -> i64:\n    return x + y\n\n\nx = 1\ny = 2\nz = 3\nprint(f(), z)\n");
    let tops: Vec<_> = c.tops.iter().map(|(n, t)| format!("{n}: {t}")).collect();
    assert_eq!(tops, ["x: i64", "y: i64"], "only what functions read");
    assert!(c.has_main);
    // Its own names hide them, parameters too.
    let c = ok(
        "def f(x: str) -> str:\n    y = x\n    return y\n\n\nx = 1\ny = 2\nprint(f(\"a\"), x, y)\n",
    );
    assert!(c.tops.is_empty());
    // Methods read them as well.
    let text = "struct P:\n    v: i64\n\n    def sum(self) -> i64:\n        return self.v + x\n\n\nx = 1\nprint(P(1).sum())\n";
    assert_eq!(ok(text).tops.len(), 1);
}

#[test]
fn a_variable_is_read_below_its_line_only() {
    let f = "def f() -> i64:\n    return x\n\n\ndef g() -> i64:\n    return f()\n\n\n";
    ok(&format!("{f}x = 1\nprint(g())\n"));
    for text in [
        "print(g())\nx = 1\n",
        "x = g()\n",
        "while True:\n    print(g())\nx = 1\n",
        "y = g() |> str\nx = 1\n",
    ] {
        assert_eq!(codes(&format!("{f}{text}")), ["E0301"], "{text}");
    }
    let method = "struct P:\n    v: i64\n\n    def sum(self) -> i64:\n        return x\n\n\n";
    assert_eq!(
        codes(&format!("{method}print(P(1).sum())\nx = 1\n")),
        ["E0301"]
    );
}

#[test]
fn functions_do_not_change_the_variables_of_the_program() {
    assert_eq!(codes("def f():\n    x += 1\n\n\nx = 1\nf()\n"), ["E0301"]);
    // What is inside of a block at the top level belongs to that block.
    assert_eq!(
        codes("def f() -> i64:\n    return x\n\n\nif True:\n    x = 1\nprint(f())\n"),
        ["E0301"]
    );
}

// ---- `with` (DQ-78) ----

#[test]
fn with_needs_both_methods() {
    let of = |methods: &str| {
        format!("struct P:\n    v: i64\n{methods}\n\nwith P(1) as x:\n    print(x)\n")
    };
    let enter = "\n    def __enter__(self) -> str:\n        return \"a\"\n";
    let exit = "\n    def __exit__(self):\n        pass\n";
    ok(&of(&format!("{enter}{exit}")));
    assert_eq!(codes(&of(enter))[0], "E0407");
    assert_eq!(codes(&of(exit))[0], "E0407");
    let takes = "\n    def __exit__(self, x: i64):\n        pass\n";
    assert_eq!(codes(&of(&format!("{enter}{takes}")))[0], "E0407");
    assert_eq!(codes("with 1:\n    pass\n"), ["E0407"]);
    assert_eq!(
        codes("import orb\nwith orb.step() as x:\n    pass\n").len(),
        1
    );
    // The name belongs to the block.
    let after = format!("{}print(x)\n", of(&format!("{enter}{exit}")));
    assert_eq!(codes(&after), ["E0301"]);
}

// ---- property tests (DQ-79) ----

#[test]
fn property_tests_and_their_settings() {
    let c = ok(
        "@property_test\ndef a(x: i64) -> bool:\n    return True\n\n\n@property_test(cases=7, seed=2)\ndef b(x: list[Option[str]], t: Tensor[f32, N]) -> bool:\n    return True\n",
    );
    let all: Vec<_> = c
        .properties
        .iter()
        .map(|p| (p.name.as_str(), p.cases, p.seed))
        .collect();
    assert_eq!(all, [("a", 100, 0), ("b", 7, 2)]);
    for text in [
        "@property_test\ndef a(x: i64):\n    pass\n",
        "@property_test\ndef a(x: py) -> bool:\n    return True\n",
        "@property_test(cases=0)\ndef a(x: i64) -> bool:\n    return True\n",
        "@property_test(100)\ndef a(x: i64) -> bool:\n    return True\n",
        "@property_test(cases=\"a\")\ndef a(x: i64) -> bool:\n    return True\n",
        "@property_test\nstruct P:\n    x: i64\n\n\nprint(1)\n",
        "@generator\ndef g(x: i64) -> i64:\n    return x\n",
        "@generator\ndef g():\n    pass\n",
        "@generator\ndef g() -> i64:\n    return 1\n\n\n@generator\ndef h() -> i64:\n    return 2\n",
    ] {
        assert_eq!(codes(text), ["E0310"], "{text}");
    }
}

#[test]
fn a_generator_makes_what_cannot_be_drawn() {
    let holder =
        "struct P:\n    x: py\n\n\n@property_test\ndef a(p: P) -> bool:\n    return True\n";
    assert_eq!(codes(holder), ["E0310"]);
    ok(&format!(
        "{holder}\n\n@generator\ndef one() -> P:\n    return P(1)\n"
    ));
    // A type can be in itself.
    ok(
        "struct Node:\n    next: Option[Node]\n\n\n@property_test\ndef a(n: Node) -> bool:\n    return True\n",
    );
}

// ---- found by the review of M6 ----

const DOOR: &str = "struct Door:\n    log: list[str]\n\n    def __enter__(self) -> list[str]:\n        return self.log\n\n    def __exit__(self):\n        self.log.append(\"a\")\n\n\n";

#[test]
fn a_parallel_loop_knows_the_variables_at_the_top_level() {
    let top = "xs: list[i64] = [0]\nys = xs\n";
    let reads = "def get(i: i64) -> i64:\n    return xs[i]\n\n\n";
    for (text, want) in [
        // Changed in a function, by itself and through others
        ("def f():\n    par for i in range(9):\n        xs.append(i)\n\n\n", "f()\n"),
        ("def f():\n    zs = xs\n    zs.append(1)\n\n\ndef g():\n    f()\n\n\n", "par for i in range(9):\n    g()\n"),
        ("struct P:\n    v: i64\n\n    def f(self):\n        xs[0] = 1\n\n\n", "par for i in range(9):\n    P(i).f()\n"),
        ("def f() -> i64:\n    xs.append(1)\n    return 1\n\n\nstruct P:\n    v: i64 = f()\n\n\n", "par for i in range(9):\n    p = P()\n"),
        // Read in a function, and written by the other iterations
        (reads, "par for i in range(9):\n    xs[i] = get(i)\n"),
        ("def f():\n    par for i in range(9):\n        xs[i] = xs[0]\n\n\n", "f()\n"),
    ]
    .map(|(a, b)| (format!("{a}{top}{b}"), "E0415")) {
        assert_eq!(codes(&text), [want], "{text}");
    }
    for (a, b) in [
        (
            reads,
            "zs: list[i64] = [0]\npar for i in range(9):\n    zs[i] = get(i)\n",
        ),
        (
            "def f():\n    par for i in range(9):\n        xs[i] = i\n\n\n",
            "f()\n",
        ),
        (
            "def f(n: i64) -> i64:\n    own = [n]\n    own.append(len(xs))\n    return len(own)\n\n\n",
            "par for i in range(9):\n    k = f(i)\n",
        ),
    ] {
        ok(&format!("{a}{top}{b}"));
    }
}

#[test]
fn a_parallel_loop_knows_what_with_does() {
    for body in [
        "    with d:\n        pass\n",
        "    with Door(log):\n        pass\n",
        "    with d as all:\n        all.append(\"b\")\n",
    ] {
        let text =
            format!("{DOOR}log: list[str] = []\nd = Door(log)\npar for i in range(9):\n{body}");
        assert!(codes(&text).contains(&"E0415"), "{text}");
    }
    ok(&format!(
        "{DOOR}par for i in range(9):\n    with Door([]) as all:\n        all.append(\"b\")\n"
    ));
    let loud = "struct Loud:\n    n: i64\n\n    def __enter__(self):\n        pass\n\n    def __exit__(self):\n        print(self.n)\n\n\n";
    let par = format!("{loud}par for i in range(9):\n    with Loud(i):\n        pass\n");
    assert_eq!(codes(&par), ["E0415"]);
    let f =
        "def f(x: Tensor[f32, N]) -> Tensor[f32]:\n    with Loud(1):\n        return x.sum()\n\n\n";
    let grads = format!(
        "{loud}{f}def g(x: Tensor[f32, N]) -> Tensor[f32, N]:\n    return grad(f)(x)\n\n\nprint(1)\n"
    );
    assert_eq!(codes(&grads), ["E0420"]);
}

#[test]
fn a_gradient_does_not_change_variables_at_the_top_level() {
    let f = "def f(x: Tensor[f32, N]) -> Tensor[f32]:\n    log.append(1)\n    return x.sum()\n\n\n";
    let text = format!(
        "{f}def g(x: Tensor[f32, N]) -> Tensor[f32, N]:\n    return grad(f)(x)\n\n\nlog = [0]\n"
    );
    assert_eq!(codes(&text), ["E0420"]);
}

#[test]
fn with_and_default_values_read_variables_too() {
    let late = "log: list[str] = []\n";
    let door = "struct Door:\n    n: i64\n\n    def __enter__(self):\n        pass\n\n    def __exit__(self):\n        log.append(\"a\")\n\n\n";
    let with = "with Door(1):\n    pass\n";
    assert_eq!(codes(&format!("{door}{with}{late}")), ["E0301"]);
    assert_eq!(
        codes(&format!(
            "{door}if True:\n    {}\n{late}",
            with.replace('\n', "\n    ")
        )),
        ["E0301"]
    );
    let c = ok(&format!("{door}{late}{with}"));
    assert!(c.read_at_exit.contains("log"));
    let p = "def g() -> i64:\n    return len(log)\n\n\nstruct P:\n    n: i64 = g()\n\n\n";
    assert_eq!(codes(&format!("{p}print(P().n)\n{late}")), ["E0301"]);
    ok(&format!("{p}{late}print(P().n)\n"));
}

#[test]
fn a_test_needs_values_that_end() {
    let test = "@property_test\ndef a(x: T) -> bool:\n    return True\n";
    for (types, good) in [
        ("struct T:\n    next: T\n\n\n", false),
        (
            "struct T:\n    next: U\n\n\nstruct U:\n    next: T\n\n\n",
            false,
        ),
        ("enum T:\n    A(T)\n    B(T, T)\n\n\n", false),
        ("enum T:\n    A(T)\n    B(i64)\n\n\n", true),
        ("struct T:\n    next: list[T]\n\n\n", true),
        ("struct T:\n    next: Result[T, i64]\n\n\n", true),
        (
            "struct T:\n    next: T\n\n\n@generator\ndef g() -> T:\n    return g()\n\n\n",
            true,
        ),
    ] {
        let text = format!("{types}{test}");
        let want: &[&str] = if good { &[] } else { &["E0310"] };
        assert_eq!(run(&text).err().unwrap_or_default(), want, "{text}");
    }
}

/// A program with a `par for` at the end, and the functions it uses.
fn par(before: &str, body: &str) -> String {
    format!("{before}xs: list[i64] = [5, 3]\npar for i in range(9):\n{body}")
}

#[test]
fn a_parallel_loop_follows_values_through_functions_and_containers() {
    let get = "def get() -> list[i64]:\n    return xs\n\n\n";
    let holder = "struct H:\n    v: list[i64]\n\n\n";
    let enter = "struct D:\n    n: i64\n\n    def __enter__(self) -> list[i64]:\n        return xs\n\n    def __exit__(self):\n        pass\n\n\n";
    let hold = "def hold(h: H, i: i64):\n    h.v = xs\n    h.v.append(i)\n\n\n";
    let first = "def first(all: list[list[i64]]) -> list[i64]:\n    return all[0]\n\n\n";
    let fill = "def fill(all: list[list[i64]], x: list[i64]):\n    all.append(x)\n\n\n";
    for text in [
        par(get, "    get().append(i)\n"),
        par(
            &format!("{get}def f(i: i64):\n    t = get()\n    t.append(i)\n\n\n"),
            "    f(i)\n",
        ),
        par(enter, "    with D(i) as v:\n        v.append(i)\n"),
        par(
            &format!("{get}struct P:\n    n: i64\n    s: list[i64] = get()\n\n\n"),
            "    p = P(i)\n    p.s.append(i)\n",
        ),
        par(
            "",
            "    t: list[list[i64]] = []\n    t.append(xs)\n    t[0].append(i)\n",
        ),
        par(
            "",
            "    t = [[1], xs]\n    for x in t:\n        x.append(i)\n",
        ),
        par(
            "",
            "    match Some(xs):\n        case Some(x):\n            x.append(i)\n        case Nothing:\n            pass\n",
        ),
        par(
            "",
            "    d: dict[i64, list[i64]] = dict()\n    d[1] = xs\n    d[1].append(i)\n",
        ),
        par("", "    t = [xs].copy()\n    t[0].append(i)\n"),
        par(
            &format!("{holder}{hold}"),
            "    h = H([])\n    hold(h, i)\n",
        ),
        par(holder, "    h = H(xs)\n    h.v.append(i)\n"),
        par(first, "    first([xs]).append(i)\n"),
        par(
            fill,
            "    t: list[list[i64]] = []\n    fill(t, xs)\n    t[0].append(i)\n",
        ),
    ] {
        assert!(codes(&text).contains(&"E0415"), "{text}");
    }
}

#[test]
fn a_parallel_loop_knows_all_names_of_a_value() {
    let first =
        "def first(all: list[list[list[i64]]]) -> list[list[i64]]:\n    return all[0]\n\n\n";
    let fill = "def fill(all: list[list[i64]], x: list[i64]):\n    all.append(x)\n\n\n";
    let both = "def both(a: list[list[i64]], x: list[i64], i: i64):\n    b = a\n    b.append(x)\n    a[0].append(i)\n\n\n";
    let h = "struct H:\n    v: list[list[i64]]\n\n    def mine(self) -> list[list[i64]]:\n        return self.v\n\n\n";
    let t = "    t: list[list[i64]] = []\n";
    let end = "    t[0].append(i)\n";
    for (before, body) in [
        ("", "    u = t\n    u.append(xs)\n"),
        (
            "",
            "    u = t\n    v = u\n    t.append(xs)\n    v[0].append(i)\n",
        ),
        ("", "    u = t if i > 3 else [[1]]\n    u.append(xs)\n"),
        ("", "    all = [t]\n    all[0].append(xs)\n"),
        (
            "",
            "    all = [t]\n    for u in all:\n        u.append(xs)\n",
        ),
        (
            "",
            "    match Some(t):\n        case Some(u):\n            u.append(xs)\n        case Nothing:\n            pass\n",
        ),
        (first, "    first([t]).append(xs)\n"),
        (fill, "    u = t\n    fill(u, xs)\n"),
        (h, "    b = H(t)\n    b.v.append(xs)\n"),
        (h, "    b = H(t)\n    b.mine().append(xs)\n"),
        (h, "    H(t).mine().append(xs)\n"),
        // Put in first, and changed after that
        (
            "",
            "    s: list[list[list[i64]]] = []\n    s.append(t)\n    s[0].append(xs)\n",
        ),
    ] {
        let text = par(before, &format!("{t}{body}{end}"));
        assert!(codes(&text).contains(&"E0415"), "{text}");
    }
    // Functions with one parameter that put something from the top level into it
    let top = "shared: list[list[i64]] = [[0]]\n";
    let with = "def f(a: list[list[i64]]) -> list[list[i64]]:\n    a.append(shared[0])\n    return a\n\n\n";
    let own = "def f(a: list[list[i64]]):\n    a.append(shared[0])\n    a[0].append(1)\n\n\n";
    let d = "struct D:\n    v: list[list[i64]]\n\n    def __enter__(self):\n        self.v.append(shared[0])\n\n    def __exit__(self):\n        pass\n\n\n";
    for (before, body) in [
        (with, "    b = f([])\n    b[0].append(i)\n"),
        (with, "    f([])[0].append(i)\n"),
        (own, "    f([])\n"),
        (d, "    b = D([])\n    with b:\n        b.v[0].append(i)\n"),
        (
            d,
            "    v: list[list[i64]] = []\n    with D(v):\n        v[0].append(i)\n",
        ),
    ] {
        for top in [top, &top.replace("shared", "SHARED")] {
            let before = match top.starts_with("SHARED") {
                true => before.replace("shared", "SHARED"),
                false => before.to_string(),
            };
            let text = format!("{before}{top}par for i in range(9):\n{body}");
            assert!(codes(&text).contains(&"E0415"), "{text}");
        }
    }
    ok(&format!(
        "{with}{d}{top}par for i in range(9):\n    b = [[i]]\n    b.append([shared[0][0]])\n    b[0].append(i)\n    k = len(f([]))\n"
    ));
    let text = par(both, &format!("{t}    both(t, xs, i)\n"));
    assert!(codes(&text).contains(&"E0415"), "{text}");
    // Two names of something that belongs to the loop alone
    ok(&par(
        fill,
        &format!("{t}    u = t\n    fill(u, [i])\n    n = xs[0]\n    u.append([n])\n{end}"),
    ));
}

#[test]
fn a_parallel_loop_has_no_try() {
    let lib = "from python import builtins\n\n\n";
    let body =
        "    try:\n        a = i + 1\n    except PyError:\n        pass\n".replace('\n', "\n    ");
    let f = format!("def f(i: i64):\n{}\n\n", body.trim_end());
    let here = format!("{lib}def main():\n    par for i in range(9):\n    {body}\n");
    assert_eq!(codes(&here), ["E0415"], "{here}");
    let there = format!(
        "{lib}{}def main():\n    par for i in range(9):\n        f(i)\n",
        f.replace("        ", "    ")
            .replace("    a =", "        a =")
            .replace("    pass", "        pass")
    );
    assert_eq!(codes(&there), ["E0415"], "{there}");
}

#[test]
fn only_functions_that_reach_python_look_for_exceptions() {
    let c = ok(
        "import orb\nfrom python import builtins\n\n\nstruct P:\n    a: i64 = number(\"1\")\n\n    def plain(self) -> i64:\n        return twice(self.a)\n\n    def shown(self, x: py) -> str:\n        return str(x)\n\n\ndef twice(n: i64) -> i64:\n    return n * 2\n\n\ndef number(t: str) -> i64:\n    return int(builtins.int(t))\n\n\ndef deep(t: str) -> i64:\n    return twice(number(t))\n\n\ndef unused() -> i64:\n    return number(\"1\")\n\n\ndef main():\n    try:\n        p = P()\n        print(deep(\"1\"), twice(2), p.plain(), p.shown(builtins.None_))\n    except PyError:\n        pass\n",
    );
    let mut all: Vec<&str> = c.in_try.iter().map(String::as_str).collect();
    all.sort();
    assert_eq!(all, ["P::()", "P::shown", "deep", "number"]);
    // What becomes an object only when it is returned, and what Python calls
    let c = ok(
        "from python import builtins\n\n\ndef give(xs: list[i64]) -> py:\n    return xs\n\n\ndef square(x: i64) -> i64:\n    return x * x\n\n\ndef main():\n    try:\n        give([1])\n        print(builtins.map(square, [1]), square(1))\n    except PyError:\n        pass\n",
    );
    let mut all: Vec<&str> = c.in_try.iter().map(String::as_str).collect();
    all.sort();
    assert_eq!(all, ["give", "square"]);
}

/// The same with the library.
fn loaded(text: &str) -> Result<Checked, Vec<&'static str>> {
    let mut files = SourceMap::new(Source::new("t.scep", text));
    let library = |path: &[String]| {
        let file = format!("../../stdlib/{}.scep", path.join("/"));
        let text = std::fs::read_to_string(&file).expect("a module of the library");
        Ok((file, text))
    };
    let module = load_program(&mut files, &library).expect("loads");
    check(&module).map_err(|e| e.diagnostics.iter().map(|d| d.code).collect())
}

#[test]
fn a_loop_can_leave_a_tensor_with_the_shape_at_a_break() {
    let start = "import orb\n\n\ndef main():\n    x = orb.ones(2)\n";
    let end = "    y: Tensor[f32, 3] = x\n    z: Tensor[f32, 2] = x\n";
    let usual = loaded(&format!("{start}    print(x)\n")).expect("checks");
    for body in [
        "    while True:\n        if x.sum().item() > 1.0:\n            x = orb.ones(3)\n            break\n",
        "    for i in range(3):\n        if i > 1:\n            x = orb.ones(3)\n            break\n",
        "    for i in range(3):\n        t = orb.ones(5)\n        if i > 1:\n            u = orb.ones(6)\n            x = orb.ones(3)\n            continue\n",
        "    for i in range(3):\n        for k in range(3):\n            if k > 1:\n                x = orb.ones(3)\n                break\n",
        "    for i in range(3):\n        try:\n            x = orb.ones(3)\n            break\n        except PyError:\n            pass\n",
    ] {
        let text = format!("{start}{body}{end}");
        let c = loaded(&text).unwrap_or_else(|codes| panic!("{codes:?} for:\n{text}"));
        assert_eq!(c.shape_checks.len(), usual.shape_checks.len() + 2, "{text}");
    }
    // In the loop itself nothing has changed yet.
    ok_loaded(
        &format!(
            "{start}    while True:\n        y: Tensor[f32, 2] = x\n        if y.sum().item() > 1.0:\n            x = orb.ones(3)\n            break\n"
        ),
        usual.shape_checks.len(),
    );
}

fn ok_loaded(text: &str, checks: usize) {
    let c = loaded(text).unwrap_or_else(|codes| panic!("{codes:?} for:\n{text}"));
    assert_eq!(c.shape_checks.len(), checks, "{text}");
}

#[test]
fn a_try_can_leave_a_tensor_with_either_shape() {
    let lib = "import orb\nfrom python import builtins\n\n\ndef main():\n    x = orb.ones(2)\n    try:\n        n = int(builtins.int(\"a\"))\n";
    // None of these can be decided before the program runs.
    for rest in [
        "        x = orb.ones(3)\n    except PyError:\n        y: Tensor[f32, 2] = x\n",
        "        x = orb.ones(3)\n        n = int(builtins.int(\"a\"))\n    except PyError:\n        y: Tensor[f32, 3] = x\n",
        "        x = orb.ones(3)\n        x = orb.ones(2)\n    except PyError:\n        y: Tensor[f32, 3] = x\n",
        "        if n > 1:\n            x = orb.ones(3)\n            n = int(builtins.int(\"a\"))\n            return\n    except PyError:\n        y: Tensor[f32, 3] = x\n",
        "        x = orb.ones(3)\n    except PyError:\n        pass\n    y: Tensor[f32, 3] = x\n",
        "        x = orb.ones(3)\n    except PyError:\n        pass\n    y: Tensor[f32, 2] = x\n",
    ] {
        let text = format!("{lib}{rest}");
        let plain = lib.replace("    try:", "    y: Tensor[f32, 2] = x\n    if True:");
        let usual = loaded(&plain).expect("checks").shape_checks.len();
        let c = loaded(&text).unwrap_or_else(|codes| panic!("{codes:?} for:\n{text}"));
        assert_eq!(c.shape_checks.len(), usual + 1, "{rest}");
    }
    // A declared shape stays.
    let declared = lib.replace("x = orb.ones(2)", "x: Tensor[f32, 2] = orb.ones(2)");
    let twice = "        x = orb.ones(2)\n        x = orb.zeros(2)\n    except PyError:\n        pass\n    x = orb.ones(3)\n";
    let c = loaded(&format!("{declared}{twice}"));
    assert_eq!(c.err().unwrap_or_default(), ["E0417"]);
    // The block has been left, so the shape is that of the handler.
    let left = "        x = orb.ones(3)\n        return\n    except PyError:\n        x = orb.ones(4)\n    y: Tensor[f32, 3] = x\n";
    let c = loaded(&format!("{lib}{left}"));
    assert_eq!(c.err().unwrap_or_default(), ["E0417"]);
}

#[test]
fn a_parallel_loop_may_change_what_it_has_made_itself() {
    let buf = "struct Buf:\n    n: i64\n    v: list[i64]\n\n    def __enter__(self) -> Buf:\n        self.v.append(self.n)\n        return self\n\n    def __exit__(self):\n        self.v.clear()\n\n\n";
    let copies = "def smallest(i: i64) -> i64:\n    t = xs.copy()\n    t.append(i)\n    t.sort()\n    u = [xs[0]]\n    u.append(i)\n    for x in xs:\n        v = [x]\n        v.append(i)\n    b = Buf(xs[1], [xs[0]])\n    b.n += 1\n    b.v.append(2)\n    return t[0]\n\n\n";
    for text in [
        par(&format!("{buf}{copies}"), "    a = smallest(i)\n"),
        // The same with a constant
        format!(
            "{buf}{}def main():\n    par for i in range(9):\n        a = smallest(i)\n",
            copies.replace("xs", "XS")
        ) + "\n\nXS: list[i64] = [5, 3]\n",
        par(
            &format!("{buf}n = 3\n"),
            "    with Buf(n, []) as b:\n        b.n += b.v[0]\n    c = Buf(n, [n])\n    c.v.append(i)\n",
        ),
        par(
            "def tail(x: list[i64]) -> list[i64]:\n    out = [0]\n    out.extend(x)\n    return out\n\n\n",
            "    t = tail(xs)\n    t.append(i)\n",
        ),
        par(
            "",
            "    t = [xs.copy(), [2]]\n    t[0].append(i)\n    s = str(xs)\n    s += \"a\"\n",
        ),
    ] {
        ok(&text);
    }
    // A gradient only needs numbers of a list at the top level.
    let loss = "def loss(p: Tensor[f32]) -> Tensor[f32]:\n    t = [ws[0]]\n    t.append(ws[1])\n    return p * t[0] * t[1]\n\n\ndef g(p: Tensor[f32]) -> Tensor[f32]:\n    return grad(loss)(p)\n\n\n";
    ok(&format!(
        "{loss}ws: list[f32] = [5.0, 3.0]\nprint(len(ws))\n"
    ));
}
