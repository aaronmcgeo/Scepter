//! Focused checker tests: one rule per test. (The corpus test compares whole diagnostics with the
//! prototype; these say what each rule is for.)

use scepter_sema::{CallKind, Checked, Type, check};
use scepter_syntax::ast::{ExprKind, Item, StmtKind};
use scepter_syntax::lexer::lex;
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
