//! Parser tests, ported from `prototype/tests/test_parser.py` (same inputs, same expected shapes).

use scepter_syntax::ast::{Item, Module, StmtKind};
use scepter_syntax::diagnostics::Diagnostic;
use scepter_syntax::dump::{sexp_expr, sexp_item, sexp_stmts, sexp_type};
use scepter_syntax::lexer::lex;
use scepter_syntax::parser::parse;
use scepter_syntax::source::Source;

fn try_module(text: &str) -> Result<Module, Vec<Diagnostic>> {
    let source = Source::new("t.scep", text);
    let tokens = lex(&source).map_err(|e| e.diagnostics)?;
    parse(tokens).map_err(|e| e.diagnostics)
}

fn module(text: &str) -> Module {
    try_module(text).unwrap_or_else(|d| panic!("parse failed: {d:?}"))
}

fn errors(text: &str) -> Vec<Diagnostic> {
    try_module(text).expect_err("parsing should fail")
}

fn codes(text: &str) -> Vec<&'static str> {
    errors(text).iter().map(|d| d.code).collect()
}

/// The shape of one expression.
fn expr(text: &str) -> String {
    let m = module(&format!("def f():\n    x = {text}\n"));
    let Item::Func(f) = &m.items[0] else {
        panic!("not a function")
    };
    let StmtKind::Assign { value, .. } = &f.body[0].kind else {
        panic!("not an assignment")
    };
    sexp_expr(value)
}

/// The shape of the statements in a function body.
fn stmts(text: &str) -> String {
    let body: String = text
        .trim_matches('\n')
        .split('\n')
        .map(|l| format!("    {l}\n"))
        .collect();
    let m = module(&format!("def f():\n{body}"));
    let Item::Func(f) = &m.items[0] else {
        panic!("not a function")
    };
    sexp_stmts(&f.body)
}

// ---- precedence and associativity ----

#[test]
fn multiplication_is_a_child_of_addition() {
    assert_eq!(
        expr("1 + 2 * 3"),
        "(Binary + (IntLit 1) (Binary * (IntLit 2) (IntLit 3)))"
    );
}

#[test]
fn parentheses_override_precedence() {
    assert_eq!(
        expr("(1 + 2) * 3"),
        "(Binary * (Binary + (IntLit 1) (IntLit 2)) (IntLit 3))"
    );
}

#[test]
fn subtraction_is_left_associative() {
    assert_eq!(
        expr("a - b - c"),
        "(Binary - (Binary - (Name a) (Name b)) (Name c))"
    );
}

#[test]
fn power_is_right_associative() {
    assert_eq!(
        expr("a ** b ** c"),
        "(Binary ** (Name a) (Binary ** (Name b) (Name c)))"
    );
    assert_eq!(
        expr("a if c else b if d else e"),
        "(Ternary (Name c) (Name a) (Ternary (Name d) (Name b) (Name e)))"
    );
}

#[test]
fn power_binds_tighter_than_a_unary_minus_on_its_left() {
    assert_eq!(expr("-a ** 2"), "(Unary - (Binary ** (Name a) (IntLit 2)))");
}

#[test]
fn power_accepts_a_negative_exponent() {
    assert_eq!(expr("a ** -1"), "(Binary ** (Name a) (Unary - (IntLit 1)))");
}

#[test]
fn double_negation_and_bitwise_not() {
    assert_eq!(expr("--a"), "(Unary - (Unary - (Name a)))");
    assert_eq!(expr("~a"), "(Unary ~ (Name a))");
}

#[test]
fn all_the_arithmetic_levels_in_one_expression() {
    // | < ^ < & < shift < sum < term
    assert_eq!(
        expr("a | b ^ c & d << e + f * g"),
        "(Binary | (Name a) (Binary ^ (Name b) (Binary & (Name c) (Binary << (Name d) \
         (Binary + (Name e) (Binary * (Name f) (Name g)))))))"
    );
}

#[test]
fn matrix_multiply_sits_at_the_multiplication_level() {
    assert_eq!(
        expr("a @ b + c"),
        "(Binary + (Binary @ (Name a) (Name b)) (Name c))"
    );
}

#[test]
fn logic_levels_not_and_or() {
    assert_eq!(
        expr("a or b and not c"),
        "(Binary or (Name a) (Binary and (Name b) (Unary not (Name c))))"
    );
}

#[test]
fn comparison_binds_tighter_than_not() {
    assert_eq!(
        expr("not a < b"),
        "(Unary not (Binary < (Name a) (Name b)))"
    );
}

#[test]
fn not_is_only_allowed_where_the_grammar_puts_it() {
    // `a == not b` is not valid: `not` sits between `and` and the comparisons.
    assert_eq!(codes("def f():\n    x = a == not b\n"), ["E0201"]);
    assert_eq!(
        expr("a and not b == c"),
        "(Binary and (Name a) (Unary not (Binary == (Name b) (Name c))))"
    );
}

#[test]
fn ternary_and_its_nesting() {
    assert_eq!(
        expr("a if c else b"),
        "(Ternary (Name c) (Name a) (Name b))"
    );
    assert_eq!(
        expr("a or b if c and d else e"),
        "(Ternary (Binary and (Name c) (Name d)) (Binary or (Name a) (Name b)) (Name e))"
    );
}

#[test]
fn chained_comparison_is_an_error() {
    assert_eq!(codes("def f():\n    x = a < b < c\n"), ["E0205"]);
    let d = &errors("def f():\n    x = a < b < c\n")[0];
    assert_eq!((d.span.line, d.span.col), (2, 15)); // the second `<`
}

// ---- the pipe ----

#[test]
fn pipe_turns_into_a_call() {
    assert_eq!(expr("x |> f"), "(Call (Name f) [(Arg _ (Name x))])");
}

#[test]
fn pipe_with_arguments_puts_the_left_value_first() {
    assert_eq!(
        expr("x |> f(y)"),
        "(Call (Name f) [(Arg _ (Name x)) (Arg _ (Name y))])"
    );
}

#[test]
fn pipe_is_left_associative_and_the_loosest() {
    assert_eq!(
        expr("a + 1 |> f |> g"),
        "(Call (Name g) [(Arg _ (Call (Name f) [(Arg _ (Binary + (Name a) (IntLit 1)))]))])"
    );
}

// ---- postfix: calls, indexing, fields ----

#[test]
fn calls_indexing_and_fields_chain_left_to_right() {
    assert_eq!(
        expr("a.b(1)[2].c"),
        "(Attribute (Index (Call (Attribute (Name a) b) [(Arg _ (IntLit 1))]) (IntLit 2)) c)"
    );
}

#[test]
fn keyword_and_positional_arguments_and_a_trailing_comma() {
    assert_eq!(
        expr("P(1, y=2,)"),
        "(Call (Name P) [(Arg _ (IntLit 1)) (Arg y (IntLit 2))])"
    );
}

#[test]
fn list_literals() {
    assert_eq!(expr("[]"), "(ListLit [])");
    assert_eq!(expr("[1, 2,]"), "(ListLit [(IntLit 1) (IntLit 2)])");
}

#[test]
fn literals_keep_their_suffix() {
    assert_eq!(expr("10u8"), "(IntLit 10 u8)");
    assert_eq!(expr("1.5f32"), "(FloatLit 1.5 f32)");
    assert_eq!(expr("\"s\""), "(StrLit s)");
    assert_eq!(expr("True"), "(BoolLit True)");
    assert_eq!(expr("None"), "(NoneLit)");
}

// ---- statements ----

#[test]
fn assignment_forms() {
    assert_eq!(stmts("x = 1"), "[(Assign (Name x) _ (IntLit 1))]");
    assert_eq!(
        stmts("x: f64 = 1"),
        "[(Assign (Name x) (TypeRef f64 []) (IntLit 1))]"
    );
    assert_eq!(
        stmts("xs[0] = 1"),
        "[(Assign (Index (Name xs) (IntLit 0)) _ (IntLit 1))]"
    );
    assert_eq!(
        stmts("p.x = 1"),
        "[(Assign (Attribute (Name p) x) _ (IntLit 1))]"
    );
}

#[test]
fn augmented_assignment() {
    assert_eq!(stmts("x += 1"), "[(AugAssign + (Name x) (IntLit 1))]");
    assert_eq!(stmts("x **= 2"), "[(AugAssign ** (Name x) (IntLit 2))]");
    assert_eq!(stmts("x //= 2"), "[(AugAssign // (Name x) (IntLit 2))]");
}

#[test]
fn simple_statements() {
    assert_eq!(
        stmts("pass\nreturn\nreturn 1"),
        "[(Pass) (Return _) (Return (IntLit 1))]"
    );
}

#[test]
fn if_elif_else_nests_the_elif_in_the_else_part() {
    assert_eq!(
        stmts("if a:\n    pass\nelif b:\n    pass\nelse:\n    pass"),
        "[(If (Name a) [(Pass)] [(If (Name b) [(Pass)] [(Pass)])])]"
    );
}

#[test]
fn while_for_and_par_for() {
    assert_eq!(stmts("while a:\n    break"), "[(While (Name a) [(Break)])]");
    assert_eq!(
        stmts("for i in xs:\n    continue"),
        "[(For i (Name xs) [(Continue)] False)]"
    );
    assert_eq!(
        stmts("par for i in xs:\n    pass"),
        "[(For i (Name xs) [(Pass)] True)]"
    );
}

#[test]
fn comptime_block() {
    assert_eq!(stmts("comptime:\n    pass"), "[(Comptime [(Pass)])]");
}

#[test]
fn match_and_every_kind_of_pattern() {
    let got = stmts(
        "match v:\n\
         \x20   case _:\n        pass\n\
         \x20   case 0:\n        pass\n\
         \x20   case -1:\n        pass\n\
         \x20   case \"a\":\n        pass\n\
         \x20   case True:\n        pass\n\
         \x20   case x:\n        pass\n\
         \x20   case Circle(r, _):\n        pass\n\
         \x20   case Shape.Rect(w, h):\n        pass\n\
         \x20   case Empty():\n        pass\n",
    );
    assert_eq!(
        got,
        "[(Match (Name v) [\
         (Case (WildcardPat) [(Pass)]) \
         (Case (LiteralPat (IntLit 0)) [(Pass)]) \
         (Case (LiteralPat (Unary - (IntLit 1))) [(Pass)]) \
         (Case (LiteralPat (StrLit a)) [(Pass)]) \
         (Case (LiteralPat (BoolLit True)) [(Pass)]) \
         (Case (NamePat x) [(Pass)]) \
         (Case (VariantPat _ Circle [r _]) [(Pass)]) \
         (Case (VariantPat Shape Rect [w h]) [(Pass)]) \
         (Case (VariantPat _ Empty []) [(Pass)])\
         ])]"
    );
}

// ---- definitions ----

#[test]
fn function_with_parameters_and_return_type() {
    let m = module("def add(a: i64, b: list[f64]) -> i64:\n    return 1\n");
    assert_eq!(
        sexp_item(&m.items[0]),
        "(FuncDef add [(Param a (TypeRef i64 [])) (Param b (TypeRef list [(TypeRef f64 [])]))] \
         (TypeRef i64 []) [(Return (IntLit 1))])"
    );
}

#[test]
fn function_without_a_return_type() {
    let m = module("def f():\n    pass\n");
    let Item::Func(f) = &m.items[0] else { panic!() };
    assert!(f.ret.is_none());
}

#[test]
fn struct_with_fields_defaults_and_methods() {
    let m = module(
        "struct P:\n    x: f64\n    n: i64 = 1\n\n    def get(self) -> f64:\n        return 1.0\n",
    );
    let Item::Struct(s) = &m.items[0] else {
        panic!()
    };
    let names: Vec<_> = s.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["x", "n"]);
    assert!(s.fields[1].default.is_some());
    assert_eq!(s.methods[0].name, "get");
    assert_eq!(s.methods[0].params[0].name, "self");
    assert!(s.methods[0].params[0].ty.is_none());
    assert!(!s.is_model);
}

#[test]
fn model_is_a_struct_with_a_flag() {
    let m = module("model N:\n    w: Tensor[f32, 784, B]\n");
    let Item::Struct(s) = &m.items[0] else {
        panic!()
    };
    assert!(s.is_model);
    assert_eq!(
        sexp_type(&s.fields[0].ty),
        "(TypeRef Tensor [(TypeRef f32 []) (IntDim 784) (TypeRef B [])])"
    );
}

#[test]
fn enum_with_payloads() {
    let m = module("enum S:\n    A(f64, i64)\n    B\n");
    assert_eq!(
        sexp_item(&m.items[0]),
        "(EnumDef S [(Variant A [(TypeRef f64 []) (TypeRef i64 [])]) (Variant B [])])"
    );
}

#[test]
fn constant() {
    let m = module("N: i64 = 5\n");
    assert_eq!(
        sexp_item(&m.items[0]),
        "(ConstDef N (TypeRef i64 []) (IntLit 5))"
    );
}

#[test]
fn none_return_type_and_empty_module() {
    let m = module("def f() -> None:\n    pass\n");
    let Item::Func(f) = &m.items[0] else { panic!() };
    assert_eq!(f.ret.as_ref().map(|t| t.name.as_str()), Some("None"));
    assert!(module("# only a comment\n").items.is_empty());
}

#[test]
fn expression_ids_are_unique_and_counted() {
    let m = module("def f():\n    x = 1 + 2 * 3\n");
    assert_eq!(m.expr_count, 6); // x, 1, 2, 3, 2*3, 1+(2*3): the target `x` is an expression too
}

// ---- syntax errors ----

#[test]
fn top_level_statement() {
    assert_eq!(codes("return 1\n"), ["E0208"]);
}

#[test]
fn missing_block() {
    assert_eq!(codes("def f():\npass\n"), ["E0202"]);
    assert_eq!(codes("def f(): pass\n"), ["E0202"]);
}

#[test]
fn unexpected_indent() {
    assert_eq!(codes("def f():\n    x = 1\n        y = 2\n"), ["E0203"]);
}

#[test]
fn invalid_assignment_target() {
    assert_eq!(codes("def f():\n    1 = x\n"), ["E0204"]);
    assert_eq!(codes("def f():\n    f(x) += 1\n"), ["E0204"]);
}

#[test]
fn expected_a_type() {
    assert_eq!(codes("def f(a: 5):\n    pass\n"), ["E0206"]);
    assert_eq!(codes("def f() -> :\n    pass\n"), ["E0206"]);
}

#[test]
fn invalid_pattern() {
    assert_eq!(
        codes("def f():\n    match x:\n        case 1.5:\n            pass\n"),
        ["E0207"]
    );
}

#[test]
fn unsupported_syntax() {
    assert_eq!(codes("def f[T](x: T):\n    pass\n"), ["E0209"]);
    assert_eq!(codes("def f():\n    def g():\n        pass\n"), ["E0209"]);
    assert_eq!(codes("def f():\n    x = {1: 2}\n"), ["E0209"]);
}

#[test]
fn every_parameter_needs_a_type() {
    assert_eq!(codes("def f(a):\n    pass\n"), ["E0201"]);
}

#[test]
fn unexpected_token_message_says_what_was_found() {
    // the lexer stops first: an unclosed bracket
    assert_eq!(codes("def f():\n    x = (1 +\n"), ["E0107"]);
    let d = &errors("def f():\n    x = 1 +\n")[0];
    assert_eq!(d.code, "E0201");
    assert!(d.label.contains("end of line"));
}

#[test]
fn several_errors_are_reported_in_one_run() {
    let src = "def f():\n    1 = x\n    y = 2 +\n    return 3\n\ndef g(a):\n    pass\n";
    assert_eq!(codes(src), ["E0204", "E0201", "E0201"]);
}

#[test]
fn recovery_skips_the_block_under_a_broken_header() {
    // The broken `if` line has a body; its errors must not be reported again.
    assert_eq!(
        codes("def f():\n    if :\n        1 = 2\n    return 1\n"),
        ["E0201"]
    );
}

#[test]
fn error_span_points_at_the_offending_token() {
    let d = &errors("def f():\n    x = 1 +\n")[0];
    assert_eq!((d.span.line, d.span.col), (2, 12));
}

#[test]
fn at_most_twenty_errors_are_reported() {
    let src = "x = = 1\n".repeat(50);
    assert_eq!(errors(&src).len(), 20);
}

// ---- Python (DQ-76) ----

fn imports(text: &str) -> Vec<String> {
    let of = |i: &Item| match i {
        Item::Const(c) => format!("{} = {}", c.name, c.python_module().unwrap()),
        _ => panic!("not an import"),
    };
    module(text).items.iter().map(of).collect()
}

#[test]
fn every_name_from_python_is_a_constant() {
    assert_eq!(
        imports("from python import numpy as np, json\n"),
        ["np = numpy", "json = json"]
    );
    assert_eq!(
        imports("from python.os import path as p\nfrom python.a.b import c\n"),
        ["p = os.path", "c = a.b.c"]
    );
    assert_eq!(
        imports("import python.json as pyjson\nimport python.os.path as p\n"),
        ["pyjson = json", "p = os.path"]
    );
}

#[test]
fn imports_from_python_that_are_not_complete() {
    let first = |text: &str| {
        let e = errors(text).remove(0);
        (e.code, e.help)
    };
    let (code, help) = first("import python.json\n");
    assert_eq!(code, "E0201");
    assert!(help.contains("`import python.json as json`"), "{help}");
    for text in ["import python\n", "import python as p\n"] {
        let (code, help) = first(text);
        assert_eq!(code, "E0306");
        assert!(help.contains("`from python import json`"), "{help}");
    }
    assert_eq!(
        imports("from python.re import match as m\n"),
        ["m = re.match"]
    );
    let (code, help) = first("from python.re import match\n");
    assert_eq!(code, "E0201");
    assert!(help.contains("`import match as match_`"), "{help}");
    assert_eq!(first("from python import\n").0, "E0201");
    assert_eq!(first("from python import json as\n").0, "E0201");
}

#[test]
fn as_is_a_reserved_word_everywhere_else() {
    for text in [
        "as = 1\n",
        "import a as b\n",
        "from a import b as c\n",
        "def f():\n    as = 1\n",
        "def f(as: i64):\n    pass\n",
        "def f():\n    x = 1 + as\n",
    ] {
        let e = errors(text);
        assert_eq!((e.len(), e[0].code), (1, "E0108"), "{text}{e:?}");
    }
}

#[test]
fn slices_and_several_indexes() {
    assert_eq!(
        expr("a[1:2]"),
        "(Index (Name a) (Slice [(IntLit 1) (IntLit 2) _]))"
    );
    assert_eq!(
        expr("a[::-1]"),
        "(Index (Name a) (Slice [_ _ (Unary - (IntLit 1))]))"
    );
    assert_eq!(
        expr("a[0, 1:]"),
        "(Index (Name a) (Tuple [(IntLit 0) (Slice [(IntLit 1) _ _])]))"
    );
}

// ---- decorators (DQ-77) ----

#[test]
fn decorators_belong_to_the_definition_below() {
    let m = module(
        "@export\ndef f():\n    pass\n\n\n@export\n@other(1, x=2)\nstruct P:\n    x: i64\n\n\ndef g():\n    pass\n",
    );
    let Item::Func(f) = &m.items[0] else {
        panic!("a function")
    };
    assert!(f.is_exported() && f.decorators.len() == 1);
    assert!(sexp_item(&m.items[0]).contains("(Decorator export [])"));
    let Item::Struct(p) = &m.items[1] else {
        panic!("a struct")
    };
    assert_eq!(p.decorators[1].name, "other");
    assert_eq!(p.decorators[1].args[1].name.as_deref(), Some("x"));
    let Item::Func(g) = &m.items[2] else {
        panic!("a function")
    };
    assert!(!g.is_exported());
}

#[test]
fn decorators_that_are_not_complete() {
    assert_eq!(codes("@export\nX: i64 = 1\n"), ["E0201"]);
    assert_eq!(codes("@\ndef f():\n    pass\n")[0], "E0201");
    assert_eq!(codes("@export def f():\n    pass\n")[0], "E0201");
    assert_eq!(codes("@export\n"), ["E0201"]);
}

// ---- programs without `main` (DQ-75) ----

/// The statements at the top level, and the names of the constants that stay constants.
fn program(text: &str) -> (String, Vec<String>) {
    let m = module(text);
    let constants = m.items.iter().filter_map(|i| match i {
        Item::Const(c) => Some(c.name.clone()),
        _ => None,
    });
    let constants = constants.collect();
    let body = m.items.iter().find_map(|i| match i {
        Item::Func(f) if f.top_level => Some(sexp_stmts(&f.body)),
        _ => None,
    });
    (body.unwrap_or_default(), constants)
}

#[test]
fn statements_at_the_top_level_are_a_main() {
    let (body, constants) = program("x = 1\nprint(x)\n\n\ndef f():\n    pass\n\n\nf()\n");
    assert_eq!(constants, Vec::<String>::new());
    assert_eq!(body, stmts("x = 1\nprint(x)\nf()"));
    // Without a statement everything is as it was.
    let (body, constants) = program("X: i64 = f()\n\n\ndef main():\n    pass\n");
    assert_eq!((body.as_str(), constants.len()), ("", 1));
}

#[test]
fn constants_beside_statements_are_plain_and_never_changed() {
    let text = "A: i64 = 2 * 3\nB: i64 = A + 1\nc: i64 = 0\nd: list[i64] = []\ne: i64 = c + 1\ng: i64 = f(1)\nh: i64 = g\nc += 1\nT: str = \"t\"\n";
    let (body, constants) = program(text);
    assert_eq!(constants, ["A", "B", "T"]);
    let order: Vec<_> = ["c", "d", "e", "g", "h", "c"]
        .iter()
        .scan(0, |from, n| {
            let at = body[*from..].find(&format!("(Name {n})"))? + *from;
            *from = at + 1;
            Some(at)
        })
        .collect();
    assert_eq!(order.len(), 6, "{body}");
}

#[test]
fn a_main_and_statements_are_an_error() {
    let e = errors("print(1)\n\n\ndef main():\n    pass\n\n\nprint(2)\n");
    assert_eq!((e.len(), e[0].code), (1, "E0304"));
    assert_eq!(
        (e[0].span.line, e[0].label.as_str()),
        (1, "`main` is in line 4")
    );
}

// ---- `with` (DQ-78) ----

#[test]
fn several_contexts_are_blocks_inside_of_each_other() {
    assert_eq!(
        stmts("with a as x, b(1) as y, c:\n    pass"),
        stmts("with a as x:\n    with b(1) as y:\n        with c:\n            pass")
    );
    assert_eq!(codes("with a as 1:\n    pass\n"), ["E0201"]);
    assert_eq!(codes("with a, :\n    pass\n"), ["E0201"]);
}

// ---- `try` ----

#[test]
fn try_has_one_except_for_exceptions_of_python() {
    let m = module(
        "try:\n    f()\nexcept PyError as e:\n    pass\ntry:\n    pass\nexcept PyError:\n    f()\n",
    );
    let import = m.items.iter().find_map(|i| match i {
        Item::Import { path, names, .. } => Some((path.join("."), names.clone())),
        _ => None,
    });
    assert_eq!(
        import,
        Some(("std.python".to_string(), None)),
        "`PyError` comes from there"
    );
    for (text, title) in [
        ("try:\n    pass\n", "a `try` without `except PyError`"),
        (
            "try:\n    pass\nexcept:\n    pass\n",
            "`except` has to say what it catches",
        ),
        (
            "try:\n    pass\nexcept ValueError:\n    pass\n",
            "`except ValueError` is not possible",
        ),
        (
            "try:\n    pass\nexcept PyError:\n    pass\nexcept PyError:\n    pass\n",
            "a second `except`",
        ),
        (
            "try:\n    pass\nexcept PyError:\n    pass\nfinally:\n    pass\n",
            "a `try` has no `finally`",
        ),
        (
            "try:\n    pass\nexcept PyError:\n    pass\nelse:\n    pass\n",
            "a `try` has no `else`",
        ),
    ] {
        let e = errors(text);
        assert_eq!((e[0].code, e[0].title.as_str()), ("E0201", title), "{text}");
        assert!(e[0].help.contains("`except PyError as e:`"), "{text}");
    }
}
