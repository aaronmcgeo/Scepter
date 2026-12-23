"""Parser tests (milestone M2). They only use syntax decided in Batches A and B."""

from pathlib import Path

import pytest
from scepter_proto import ast
from scepter_proto.debug import sexp
from scepter_proto.diagnostics import CompileError
from scepter_proto.lexer import lex
from scepter_proto.parser import parse
from scepter_proto.source import Source

EXAMPLES = sorted((Path(__file__).resolve().parents[2] / "examples").glob("*.scep"))


def module(text: str) -> ast.Module:
    source = Source("t.scep", text)
    return parse(lex(source), source)


def codes(text: str) -> list[str]:
    with pytest.raises(CompileError) as err:
        module(text)
    return [d.code for d in err.value.diagnostics]


def codes_or_none(text: str) -> list[str] | None:
    try:
        module(text)
    except CompileError as err:
        return [d.code for d in err.diagnostics]
    return None


def expr(text: str) -> str:
    """The shape of one expression, as an s-expression string."""
    fn = module(f"def f():\n    x = {text}\n").items[0]
    assert isinstance(fn, ast.FuncDef)
    stmt = fn.body[0]
    assert isinstance(stmt, ast.Assign)
    return sexp(stmt.value)


def stmts(text: str) -> str:
    """The shape of the statements in a function body."""
    body = "".join("    " + line + "\n" for line in text.strip("\n").split("\n"))
    fn = module("def f():\n" + body).items[0]
    assert isinstance(fn, ast.FuncDef)
    return sexp(fn.body)


# ---- precedence and associativity ----


def test_multiplication_is_a_child_of_addition():
    assert expr("1 + 2 * 3") == "(Binary + (IntLit 1) (Binary * (IntLit 2) (IntLit 3)))"


def test_parentheses_override_precedence():
    assert expr("(1 + 2) * 3") == "(Binary * (Binary + (IntLit 1) (IntLit 2)) (IntLit 3))"


def test_subtraction_is_left_associative():
    assert expr("a - b - c") == "(Binary - (Binary - (Name a) (Name b)) (Name c))"


def test_power_is_right_associative():
    assert expr("a ** b ** c") == "(Binary ** (Name a) (Binary ** (Name b) (Name c)))"


def test_power_binds_tighter_than_a_unary_minus_on_its_left():
    assert expr("-a ** 2") == "(Unary - (Binary ** (Name a) (IntLit 2)))"


def test_power_accepts_a_negative_exponent():
    assert expr("a ** -1") == "(Binary ** (Name a) (Unary - (IntLit 1)))"


def test_double_negation_and_bitwise_not():
    assert expr("--a") == "(Unary - (Unary - (Name a)))"
    assert expr("~a") == "(Unary ~ (Name a))"


def test_all_the_arithmetic_levels_in_one_expression():
    # | < ^ < & < shift < sum < term
    assert expr("a | b ^ c & d << e + f * g") == (
        "(Binary | (Name a) (Binary ^ (Name b) (Binary & (Name c) (Binary << (Name d) "
        "(Binary + (Name e) (Binary * (Name f) (Name g)))))))"
    )


def test_matrix_multiply_sits_at_the_multiplication_level():
    assert expr("a @ b + c") == "(Binary + (Binary @ (Name a) (Name b)) (Name c))"


def test_logic_levels_not_and_or():
    assert expr("a or b and not c") == (
        "(Binary or (Name a) (Binary and (Name b) (Unary not (Name c))))"
    )


def test_comparison_binds_tighter_than_not():
    assert expr("not a < b") == "(Unary not (Binary < (Name a) (Name b)))"


def test_ternary_and_its_nesting():
    assert expr("a if c else b") == "(Ternary (Name c) (Name a) (Name b))"
    assert expr("a if c else b if d else e") == (
        "(Ternary (Name c) (Name a) (Ternary (Name d) (Name b) (Name e)))"
    )


def test_chained_comparison_is_an_error():
    assert codes("def f():\n    x = a < b < c\n") == ["E0205"]


# ---- the pipe ----


def test_pipe_turns_into_a_call():
    assert expr("x |> f") == "(Call (Name f) [(Arg _ (Name x))])"


def test_pipe_with_arguments_puts_the_left_value_first():
    assert expr("x |> f(y)") == "(Call (Name f) [(Arg _ (Name x)) (Arg _ (Name y))])"


def test_pipe_is_left_associative_and_the_loosest():
    assert expr("a + 1 |> f |> g") == (
        "(Call (Name g) [(Arg _ (Call (Name f) [(Arg _ (Binary + (Name a) (IntLit 1)))]))])"
    )


# ---- postfix: calls, indexing, fields ----


def test_calls_indexing_and_fields_chain_left_to_right():
    assert expr("a.b(1)[2].c") == (
        "(Attribute (Index (Call (Attribute (Name a) b) [(Arg _ (IntLit 1))]) (IntLit 2)) c)"
    )


def test_keyword_and_positional_arguments_and_a_trailing_comma():
    assert expr("P(1, y=2,)") == "(Call (Name P) [(Arg _ (IntLit 1)) (Arg y (IntLit 2))])"


def test_list_literals():
    assert expr("[]") == "(ListLit [])"
    assert expr("[1, 2,]") == "(ListLit [(IntLit 1) (IntLit 2)])"


def test_literals_keep_their_suffix():
    assert expr("10u8") == "(IntLit 10 u8)"
    assert expr("1.5f32") == "(FloatLit 1.5 f32)"
    assert expr('"s"') == "(StrLit s)"
    assert expr("True") == "(BoolLit True)"
    assert expr("None") == "(NoneLit)"


# ---- statements ----


def test_assignment_forms():
    assert stmts("x = 1") == "[(Assign (Name x) _ (IntLit 1))]"
    assert stmts("x: f64 = 1") == "[(Assign (Name x) (TypeRef f64 []) (IntLit 1))]"
    assert stmts("xs[0] = 1") == "[(Assign (Index (Name xs) (IntLit 0)) _ (IntLit 1))]"
    assert stmts("p.x = 1") == "[(Assign (Attribute (Name p) x) _ (IntLit 1))]"


def test_augmented_assignment():
    assert stmts("x += 1") == "[(AugAssign + (Name x) (IntLit 1))]"
    assert stmts("x **= 2") == "[(AugAssign ** (Name x) (IntLit 2))]"
    assert stmts("x //= 2") == "[(AugAssign // (Name x) (IntLit 2))]"


def test_simple_statements():
    assert stmts("pass\nreturn\nreturn 1") == "[(Pass) (Return _) (Return (IntLit 1))]"


def test_if_elif_else_nests_the_elif_in_the_else_part():
    got = stmts("if a:\n    pass\nelif b:\n    pass\nelse:\n    pass")
    assert got == "[(If (Name a) [(Pass)] [(If (Name b) [(Pass)] [(Pass)])])]"


def test_while_for_and_par_for():
    assert stmts("while a:\n    break") == "[(While (Name a) [(Break)])]"
    assert stmts("for i in xs:\n    continue") == "[(For i (Name xs) [(Continue)] False)]"
    assert stmts("par for i in xs:\n    pass") == "[(For i (Name xs) [(Pass)] True)]"


def test_comptime_block():
    assert stmts("comptime:\n    pass") == "[(Comptime [(Pass)])]"


def test_match_and_every_kind_of_pattern():
    got = stmts(
        "match v:\n"
        "    case _:\n        pass\n"
        "    case 0:\n        pass\n"
        "    case -1:\n        pass\n"
        '    case "a":\n        pass\n'
        "    case True:\n        pass\n"
        "    case x:\n        pass\n"
        "    case Circle(r, _):\n        pass\n"
        "    case Shape.Rect(w, h):\n        pass\n"
        "    case Empty():\n        pass\n"
    )
    assert got == (
        "[(Match (Name v) ["
        "(Case (WildcardPat) [(Pass)]) "
        "(Case (LiteralPat (IntLit 0)) [(Pass)]) "
        "(Case (LiteralPat (Unary - (IntLit 1))) [(Pass)]) "
        "(Case (LiteralPat (StrLit a)) [(Pass)]) "
        "(Case (LiteralPat (BoolLit True)) [(Pass)]) "
        "(Case (NamePat x) [(Pass)]) "
        "(Case (VariantPat _ Circle [r _]) [(Pass)]) "
        "(Case (VariantPat Shape Rect [w h]) [(Pass)]) "
        "(Case (VariantPat _ Empty []) [(Pass)])"
        "])]"
    )


# ---- definitions ----


def test_function_with_parameters_and_return_type():
    fn = module("def add(a: i64, b: list[f64]) -> i64:\n    return 1\n").items[0]
    assert sexp(fn) == (
        "(FuncDef add [(Param a (TypeRef i64 [])) (Param b (TypeRef list [(TypeRef f64 [])]))] "
        "(TypeRef i64 []) [(Return (IntLit 1))])"
    )


def test_function_without_a_return_type():
    fn = module("def f():\n    pass\n").items[0]
    assert isinstance(fn, ast.FuncDef) and fn.ret is None


def test_struct_with_fields_defaults_and_methods():
    src = "struct P:\n    x: f64\n    n: i64 = 1\n\n    def get(self) -> f64:\n        return 1.0\n"
    s = module(src).items[0]
    assert isinstance(s, ast.StructDef)
    assert [f.name for f in s.fields] == ["x", "n"]
    assert s.fields[1].default is not None
    assert [m.name for m in s.methods] == ["get"]
    assert s.methods[0].params[0].name == "self" and s.methods[0].params[0].type is None
    assert not s.is_model


def test_model_is_a_struct_with_a_flag():
    s = module("model N:\n    w: Tensor[f32, 784, B]\n").items[0]
    assert isinstance(s, ast.StructDef) and s.is_model
    assert (
        sexp(s.fields[0].type) == "(TypeRef Tensor [(TypeRef f32 []) (IntDim 784) (TypeRef B [])])"
    )


def test_enum_with_payloads():
    e = module("enum S:\n    A(f64, i64)\n    B\n").items[0]
    assert sexp(e) == "(EnumDef S [(Variant A [(TypeRef f64 []) (TypeRef i64 [])]) (Variant B [])])"


def test_constant():
    c = module("N: i64 = 5\n").items[0]
    assert sexp(c) == "(ConstDef N (TypeRef i64 []) (IntLit 5))"


def test_none_return_type_and_empty_module():
    fn = module("def f() -> None:\n    pass\n").items[0]
    assert isinstance(fn, ast.FuncDef) and fn.ret is not None and fn.ret.name == "None"
    assert module("# only a comment\n").items == []


# ---- syntax errors ----


def test_top_level_statement():
    assert codes("x = 1\n") == ["E0208"]


def test_missing_block():
    assert codes("def f():\npass\n") == ["E0202"]
    assert codes("def f(): pass\n") == ["E0202"]


def test_unexpected_indent():
    assert codes("def f():\n    x = 1\n        y = 2\n") == ["E0203"]


def test_invalid_assignment_target():
    assert codes("def f():\n    1 = x\n") == ["E0204"]
    assert codes("def f():\n    f(x) += 1\n") == ["E0204"]


def test_expected_a_type():
    assert codes("def f(a: 5):\n    pass\n") == ["E0206"]
    assert codes("def f() -> :\n    pass\n") == ["E0206"]


def test_invalid_pattern():
    assert codes("def f():\n    match x:\n        case 1.5:\n            pass\n") == ["E0207"]


def test_unsupported_syntax():
    assert codes("def f[T](x: T):\n    pass\n") == ["E0209"]
    assert codes("def f():\n    def g():\n        pass\n") == ["E0209"]
    assert codes("def f():\n    x = {1: 2}\n") == ["E0209"]


def test_every_parameter_needs_a_type():
    assert codes("def f(a):\n    pass\n") == ["E0201"]


def test_unexpected_token_message_says_what_was_found():
    with pytest.raises(CompileError) as err:
        module("def f():\n    x = (1 +\n")
    # the lexer stops first: an unclosed bracket
    assert err.value.diagnostics[0].code == "E0107"
    with pytest.raises(CompileError) as err:
        module("def f():\n    x = 1 +\n")
    d = err.value.diagnostics[0]
    assert d.code == "E0201" and "end of line" in d.label


def test_several_errors_are_reported_in_one_run():
    src = "def f():\n    1 = x\n    y = 2 +\n    return 3\n\ndef g(a):\n    pass\n"
    assert codes(src) == ["E0204", "E0201", "E0201"]


def test_recovery_skips_the_block_under_a_broken_header():
    # The broken `if` line has a body; its errors must not be reported again.
    src = "def f():\n    if :\n        1 = 2\n    return 1\n"
    assert codes(src) == ["E0201"]


def test_error_span_points_at_the_offending_token():
    with pytest.raises(CompileError) as err:
        module("def f():\n    x = 1 +\n")
    span = err.value.diagnostics[0].span
    assert (span.line, span.col) == (2, 12)


def test_at_most_twenty_errors_are_reported():
    assert len(codes("x = 1\n" * 50)) == 20


def test_deep_nesting_is_an_error_not_a_crash():
    nl = chr(10)
    deep = "def f():" + nl + "    x = " + "(" * 150 + "1" + ")" * 150 + nl
    assert codes(deep) == ["E0210"]
    ok = "def f():" + nl + "    x = " + "(" * 60 + "1" + ")" * 60 + nl
    assert codes_or_none(ok) is None
    assert codes("def f():" + nl + "    x = " + "-" * 200 + "1" + nl) == ["E0210"]
    ifs = "".join(" " * (4 * (i + 1)) + "if a:" + nl for i in range(120))
    assert "E0210" in codes("def f():" + nl + ifs + " " * 484 + "pass" + nl)


# ---- all the example programs ----


@pytest.mark.parametrize("path", EXAMPLES, ids=[p.name for p in EXAMPLES])
def test_every_example_parses(path: Path):
    source = Source(path.name, path.read_text(encoding="utf-8"))
    tree = parse(lex(source), source)
    assert tree.items  # each example defines at least `main`


def test_imports_and_dotted_types():
    nl = chr(10)
    m = module(
        "import geo.shapes"
        + nl
        + "from a.b import x, y"
        + nl
        + "def f(p: geo.shapes.Point):"
        + nl
        + "    pass"
        + nl
    )
    imp, frm, fn = m.items
    assert isinstance(imp, ast.Import) and imp.path == ["geo", "shapes"] and imp.names is None
    assert isinstance(frm, ast.Import) and frm.path == ["a", "b"] and frm.names == ["x", "y"]
    assert isinstance(fn, ast.FuncDef) and fn.params[0].type.name == "geo.shapes.Point"


def test_import_inside_a_function_is_an_error():
    nl = chr(10)
    assert codes("def f():" + nl + "    import x" + nl) == ["E0209"]
