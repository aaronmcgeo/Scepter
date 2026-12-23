"""Type checker tests (milestone M5). One group per kind of error, plus programs that must pass."""

import io
import textwrap

import pytest
from scepter_proto import ast
from scepter_proto.checker import check
from scepter_proto.diagnostics import CompileError, RuntimeFailure
from scepter_proto.interpreter import interpret
from scepter_proto.lexer import lex
from scepter_proto.parser import parse
from scepter_proto.source import Source
from scepter_proto.types import F64, I64


def program(body: str, defs: str = "") -> str:
    body = textwrap.indent(textwrap.dedent(body).strip("\n"), "    ")
    return textwrap.dedent(defs).strip("\n") + "\n\ndef main():\n" + body + "\n"


def front_end(text: str) -> ast.Module:
    source = Source("t.scep", text)
    module = parse(lex(source), source)
    check(module, source)
    return module


def diagnostics(body: str, defs: str = ""):
    with pytest.raises(CompileError) as err:
        front_end(program(body, defs))
    return err.value.diagnostics


def codes(body: str, defs: str = "") -> list[str]:
    try:
        front_end(program(body, defs))
    except CompileError as err:
        return [d.code for d in err.diagnostics]
    return []


def ok(body: str, defs: str = "") -> None:
    assert codes(body, defs) == []


def run_checked(body: str, defs: str = "") -> str:
    out = io.StringIO()
    interpret(front_end(program(body, defs)), out)
    return out.getvalue()


POINT = """
struct Point:
    x: f64
    y: f64

    def norm2(self) -> f64:
        return self.x * self.x + self.y * self.y
"""
SHAPE = """
enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Empty
"""

# ---- literals take the type they are used as (DQ-22) ----


def test_literals_adapt_to_the_expected_type():
    ok("""
        a: u8 = 200
        b: f64 = 1
        c: f32 = 2.5
        d: i8 = -128
        e = 5
        f = 2.5
    """)


def test_literals_adapt_to_the_other_operand():
    ok("""
        x: i32 = 7
        y: f64 = 2.0
        print(x + 1, 1 + x, y * 2, 2 * y, y / 2, x * -1)
    """)


def test_literal_adapts_to_a_parameter_and_to_a_return_type():
    ok("print(half(3))", "def half(x: f64) -> f64:\n    return x / 2\n")


def test_literal_types_are_recorded_for_the_interpreter():
    module = front_end(program("x: f64 = 1\ny = 2\nz = 1.5"))
    main = module.items[0]
    assert isinstance(main, ast.FuncDef)
    assert [s.value.ty for s in main.body if isinstance(s, ast.Assign)] == [F64, I64, F64]


def test_a_float_literal_never_becomes_an_integer():
    assert codes("x: i64 = 1.5") == ["E0401"]


# ---- E0401 mismatched types ----


@pytest.mark.parametrize(
    "body",
    [
        'x = 1\nx = "a"',  # a variable keeps its type
        'print("ten" + 3)',
        "a = 1\nb = 2.0\nprint(a + b)",  # no mixing ints and floats
        "a: i32 = 1\nb: i64 = 2\nprint(a + b)",  # nor two int types
        "a: f32 = 1.0\nb: f64 = 2.0\nprint(a < b)",
        "x: bool = 1",
        "xs: list[i64] = [1, 2.5]",
        "print(1 if True else 2.5)",
        "x: str = None",
        "double(2.5)",
    ],
)
def test_mismatched_types(body):
    defs = "def double(n: i64) -> i64:\n    return n * 2\n" + POINT
    assert codes(body, defs) == ["E0401"]


def test_mismatch_message_and_help():
    d = diagnostics("a = 1\nb = 2.0\nprint(a + b)")[0]
    assert d.title == "mismatched types"
    assert d.label == "expected i64, found f64"
    assert "i64(x)" in d.help


def test_a_function_that_returns_nothing_has_no_value():
    assert codes("x = nothing()", "def nothing():\n    pass\n") == ["E0401"]


def test_functions_are_not_values():
    assert codes("f = double", "def double(n: i64) -> i64:\n    return n\n") == ["E0401"]
    assert codes("x = print") == ["E0401"]


# ---- E0301 names ----


def test_undefined_name_with_a_suggestion():
    d = diagnostics("total = 10\nprint(totl)")[0]
    assert d.code == "E0301" and d.help == "did you mean `total`?"


def test_undefined_name_without_a_close_match_has_no_suggestion():
    assert diagnostics("print(zzzzzz)")[0].help == ""


def test_a_variable_is_not_visible_outside_its_block():
    assert codes("if True:\n    inner = 1\nprint(inner)") == ["E0301"]
    assert codes("for i in range(3):\n    pass\nprint(i)") == ["E0301"]


def test_undefined_function():
    assert codes("print(nope(1))") == ["E0301"]


def test_a_call_to_a_misspelled_function_suggests_the_real_one():
    d = diagnostics("print(doubel(2))", "def double(n: i64) -> i64:\n    return n\n")[0]
    assert d.code == "E0301" and "double" in d.help


# ---- E0302 duplicates and shadowing ----


def test_duplicate_definitions():
    assert codes("pass", "def f():\n    pass\n\ndef f():\n    pass\n") == ["E0302"]
    assert codes("pass", "struct S:\n    pass\n\nenum S:\n    A\n") == ["E0302"]
    assert codes("pass", "struct S:\n    x: i64\n    x: i64\n") == ["E0302"]
    assert codes("pass", "enum E:\n    A\n    A\n") == ["E0302"]
    assert codes("pass", "def f(a: i64, a: i64):\n    pass\n") == ["E0302"]


def test_built_in_names_cannot_be_redefined():
    assert codes("pass", "def print():\n    pass\n") == ["E0302"]
    assert codes("pass", "struct int:\n    pass\n") == ["E0302"]


def test_no_shadowing_of_an_outer_variable():
    assert codes("x = 1\nif True:\n    x: i64 = 2") == ["E0302"]
    assert codes("i = 0\nfor i in range(3):\n    pass") == ["E0302"]


# ---- E0303 unknown types ----


def test_unknown_type_with_suggestion():
    d = diagnostics("x: strng = 1")[0]
    assert d.code == "E0303" and d.help == "did you mean `str`?"


def test_wrong_number_of_type_arguments():
    assert codes("x: list[i64, i64] = []") == ["E0303"]
    assert codes("x: i64[i64] = 1") == ["E0303"]
    assert codes("x: Result[i64] = Nothing") == ["E0303"]  # and no follow-up error


# ---- E0304 main, E0305 break ----


def test_missing_main():
    with pytest.raises(CompileError) as err:
        front_end("def helper():\n    pass\n")
    assert [d.code for d in err.value.diagnostics] == ["E0304"]


def test_main_takes_nothing_and_returns_nothing():
    for text in ("def main(x: i64):\n    pass\n", "def main() -> i64:\n    return 1\n"):
        with pytest.raises(CompileError) as err:
            front_end(text)
        assert [d.code for d in err.value.diagnostics] == ["E0402"]


def test_break_and_continue_need_a_loop():
    assert codes("break") == ["E0305"]
    assert codes("continue") == ["E0305"]
    ok("while True:\n    break")
    ok("for i in range(2):\n    if i == 1:\n        continue")


# ---- E0402 argument counts ----


def test_wrong_number_of_arguments():
    defs = "def add(a: i64, b: i64) -> i64:\n    return a + b\n" + POINT
    assert codes("print(add(1))", defs) == ["E0402"]
    assert codes("print(add(1, 2, 3))", defs) == ["E0402"]
    assert codes("print(Point(1.0, 2.0).norm2(5))", defs) == ["E0402"]
    assert codes("p = Point(1.0, 2.0, 3.0)", defs) == ["E0402"]
    assert codes("print(len())") == ["E0402"]
    assert codes("for i in range():\n    pass") == ["E0402"]


def test_argument_type_errors_come_from_the_argument():
    assert codes('print(add(1, "2"))', "def add(a: i64, b: i64) -> i64:\n    return a + b\n") == [
        "E0401"
    ]


def test_keyword_arguments_only_work_for_structs():
    assert codes("print(f(a=1))", "def f(a: i64) -> i64:\n    return a\n") == ["E0402"]
    ok("p = Point(y=2.0, x=1.0)", POINT)
    assert codes("p = Point(1.0, x=2.0)", POINT) == ["E0402"]


# ---- E0403 return types, E0411 missing return ----


def test_return_type_errors():
    assert codes("pass", 'def f() -> i64:\n    return "a"\n') == ["E0403"]
    assert codes("pass", "def f() -> i64:\n    return\n") == ["E0403"]
    assert codes("pass", "def f():\n    return 1\n") == ["E0403"]


def test_missing_return():
    assert codes("pass", "def f() -> i64:\n    pass\n") == ["E0411"]
    assert codes("pass", "def f(c: bool) -> i64:\n    if c:\n        return 1\n") == ["E0411"]
    assert codes("pass", "def f(xs: list[i64]) -> i64:\n    for x in xs:\n        return x\n") == [
        "E0411"
    ]


def test_every_path_returning_is_fine():
    ok(
        "pass",
        "def f(c: bool) -> i64:\n    if c:\n        return 1\n    else:\n        return 2\n",
    )
    ok("pass", "def g(c: bool) -> i64:\n    if c:\n        return 1\n    return 2\n")


# ---- E0404 unknown fields, methods, variants ----


def test_unknown_field_and_method_with_suggestions():
    d = diagnostics("p = Point(1.0, 2.0)\nprint(p.z)", POINT)[0]
    assert d.code == "E0404"
    d = diagnostics("p = Point(1.0, 2.0)\nprint(p.nrom2())", POINT)[0]
    assert d.code == "E0404" and d.help == "did you mean `norm2`?"
    assert codes("p = Point(1.0, 2.0)\np.z = 1.0", POINT) == ["E0404"]
    assert codes("p = Point(z=1.0)", POINT)[0] == "E0404"


def test_a_method_must_be_called_and_a_field_cannot_be():
    assert codes("p = Point(1.0, 2.0)\nprint(p.norm2)", POINT) == ["E0404"]
    assert codes("p = Point(1.0, 2.0)\nprint(p.x())", POINT) == ["E0404"]


def test_unknown_variant():
    d = diagnostics("print(Shape.Circel(1.0))", SHAPE)[0]
    assert d.code == "E0404" and d.help == "did you mean `Circle`?"
    assert codes("print(Shape.Square)", SHAPE) == ["E0404"]


def test_no_fields_on_other_types():
    assert codes("x = 1\nprint(x.foo)") == ["E0404"]
    assert codes("xs = [1]\nxs.push(2)") == ["E0404"]


# ---- E0405 exhaustiveness ----


def test_missing_enum_cases():
    body = """
        s = Shape.Empty
        match s:
            case Circle(r):
                print(r)
            case Empty:
                print(0)
    """
    d = diagnostics(body, SHAPE)[0]
    assert d.code == "E0405" and d.label == "missing: Rect"


def test_exhaustive_matches_are_accepted():
    ok(
        """
        s = Shape.Empty
        match s:
            case Circle(_):
                print(1)
            case Shape.Rect(_, _):
                print(2)
            case Empty:
                print(3)
        match s:
            case Empty:
                print(0)
            case _:
                print(1)
        match s:
            case whole:
                print(whole)
        """,
        SHAPE,
    )


def test_option_result_bool_and_number_exhaustiveness():
    assert codes("match Some(1):\n    case Some(v):\n        print(v)") == ["E0405"]
    assert codes("r: Result[i64, str] = Ok(1)\nmatch r:\n    case Ok(v):\n        print(v)") == [
        "E0405"
    ]
    assert codes("match True:\n    case True:\n        print(1)") == ["E0405"]
    assert codes("match 5:\n    case 1:\n        print(1)") == ["E0405"]
    ok("match True:\n    case True:\n        print(1)\n    case False:\n        print(0)")
    ok("match 5:\n    case 1:\n        print(1)\n    case n:\n        print(n)")
    ok("match Some(1):\n    case Some(v):\n        print(v)\n    case Nothing:\n        print(0)")


# ---- E0406 cannot infer ----


def test_cannot_infer_empty_list_nothing_ok_err():
    assert codes("xs = []") == ["E0406"]
    assert codes("x = Nothing") == ["E0406"]
    assert codes("x = Ok(1)") == ["E0406"]
    assert codes("x = Err(1)") == ["E0406"]


def test_an_expected_type_makes_them_inferable():
    ok("""
        xs: list[i64] = []
        x: Option[str] = Nothing
        y: Result[i64, str] = Ok(1)
        z: Result[i64, str] = Err("no")
        w = Some(3)
        print(xs, x, y, z, w)
    """)


# ---- E0407 operators ----


def test_operators_not_defined_for_the_operand_type():
    assert codes("print(7 / 2)") == ["E0407"]  # integer division is `//`
    assert codes("print(True + True)") == ["E0407"]
    assert codes('print("a" - "b")') == ["E0407"]
    assert codes("print(~1.5)") == ["E0407"]
    assert codes("x: u8 = 1\nprint(-x)") == ["E0407"]
    assert codes("print(1.5 & 2.5)") == ["E0407"]
    assert codes("print(True < False)") == ["E0407"]
    assert codes("x = 1\nprint(x[0])") == ["E0407"]
    assert codes("print(1 @ 2)") == ["E0407"]
    assert codes("for x in 5:\n    pass") == ["E0407"]


def test_division_help_mentions_floor_division():
    d = diagnostics("print(7 / 2)")[0]
    assert "//" in d.help


# ---- E0408 conditions ----


def test_conditions_must_be_bool():
    assert codes("if 1:\n    pass") == ["E0408"]
    assert codes("while 0:\n    pass") == ["E0408"]
    assert codes('print(1 if "yes" else 2)') == ["E0408"]
    assert codes("print(not 1)") == ["E0408"]
    assert codes("print(1 and True)") == ["E0408"]
    ok("x = 3\nif x != 0 and not (x > 5):\n    pass")


# ---- E0409 not callable ----


def test_things_that_cannot_be_called():
    assert codes("x = 1\nprint(x(2))") == ["E0409"]
    assert codes("print(Shape(1.0))", SHAPE) == ["E0409"]
    assert codes("print(range(3))") == ["E0409"]


# ---- E0410 literal range ----


def test_literal_out_of_range():
    assert codes("x: u8 = 256") == ["E0410"]
    assert codes("x: i8 = -129") == ["E0410"]
    assert codes("x: u8 = -1") == ["E0410"]
    assert codes("print(300u8)") == ["E0410"]
    assert codes("print(9223372036854775808)") == ["E0410"]
    ok("x: u8 = 255\ny: i8 = -128\nz = 9223372036854775807")


# ---- E0412 patterns ----


def match_shape(pattern: str, arm: str = "pass") -> str:
    """A match on a Shape with one `case <pattern>` and a final `case _`."""
    return (
        "s = Shape.Circle(1.0)\n"
        "match s:\n"
        f"    case {pattern}:\n"
        f"        {arm}\n"
        "    case _:\n"
        "        pass"
    )


def test_patterns_that_do_not_fit():
    assert codes('match 5:\n    case "a":\n        pass\n    case _:\n        pass') == ["E0412"]
    assert codes(match_shape("Circle(a, b)"), SHAPE) == ["E0412"]
    assert codes(match_shape("Circle"), SHAPE) == ["E0412"]
    assert codes("match 5:\n    case Some(x):\n        pass\n    case _:\n        pass") == [
        "E0412"
    ]
    assert codes(
        "match 5:\n    case Shape.Empty():\n        pass\n    case _:\n        pass", SHAPE
    ) == ["E0412"]
    assert codes(match_shape("Other.Empty()"), SHAPE) == ["E0412"]


def test_pattern_with_an_unknown_variant():
    body = "s = Shape.Empty\nmatch s:\n    case Circel(r):\n        pass\n    case _:\n        pass"
    d = diagnostics(body, SHAPE)[0]
    assert d.code == "E0404" and d.help == "did you mean `Circle`?"


def test_match_bindings_have_the_payload_types():
    body = match_shape("Circle(r)", arm="n: i64 = r")  # r is an f64
    assert codes(body, SHAPE) == ["E0401"]


# ---- E0413 constants, E0414 missing fields ----


def test_assigning_to_a_constant():
    assert codes("LIMIT = 5\nprint(LIMIT)", "LIMIT: i64 = 10") == ["E0413"]
    assert codes("LIMIT += 1", "LIMIT: i64 = 10") == ["E0413"]
    ok("print(LIMIT * 2)", "LIMIT: i64 = 10")


def test_missing_struct_fields():
    d = diagnostics("p = Point(1.0)", POINT)[0]
    assert d.code == "E0414" and d.label == "missing: y"
    ok("c = Config(1)", "struct Config:\n    a: i64\n    b: i64 = 2\n")


# ---- types in annotations ----


def test_tensor_types():
    defs = """
    model Net:
        w: Tensor[f32, 784, 10]
        b: Tensor[f32, 10]

        def forward(self, x: Tensor[f32, B, 784]) -> Tensor[f32, B, 10]:
            return x @ self.w + self.b
    """
    ok("pass", defs)


def test_tensor_shape_and_type_errors():
    bad_shape = """
    def f(a: Tensor[f32, 2, 3], b: Tensor[f32, 4, 5]) -> Tensor[f32, 2, 5]:
        return a @ b
    """
    assert codes("pass", bad_shape) == ["E0401"]
    bad_dtype = """
    def f(a: Tensor[f32, 2, 3], b: Tensor[f64, 3, 5]) -> Tensor[f32, 2, 5]:
        return a @ b
    """
    assert codes("pass", bad_dtype) == ["E0401"]
    assert codes("x: Tensor[bool, 3] = 1") == ["E0303"]
    assert codes("x: Tensor[f32] = 1") == ["E0303"]


def test_grad_returns_a_function_of_the_same_type():
    ok("g = grad(square)\nprint(1)", "def square(x: f64) -> f64:\n    return x * x\n")
    assert codes("g = grad(5)") == ["E0401"]


# ---- several errors, and no cascades ----


def test_all_errors_are_reported_in_source_order():
    body = "a = undefined1\nb = 1 + 2.0\nc: u8 = 999"
    assert codes(body) == ["E0301", "E0401", "E0410"]


def test_one_mistake_gives_one_error():
    # `bad` has no type, but using it afterwards must not cause more errors.
    assert codes("bad = missing_name\nx = bad * 2\nprint(x + 1)") == ["E0301"]


# ---- the checker and the interpreter together ----


def test_integer_overflow_is_caught_at_run_time_using_the_checked_type():
    with pytest.raises(RuntimeFailure) as err:
        run_checked("x: i8 = 100\ny = x * 2\nprint(y)")
    assert err.value.diagnostic.code == "E0503"
    with pytest.raises(RuntimeFailure) as err:
        run_checked("a: u8 = 3\nb: u8 = 5\nprint(a - b)")
    assert err.value.diagnostic.code == "E0503"
    with pytest.raises(RuntimeFailure) as err:
        run_checked("x = 9223372036854775807\nprint(x + 1)")
    assert err.value.diagnostic.code == "E0503"
    with pytest.raises(RuntimeFailure) as err:
        run_checked("x: u8 = 200\nx += 100")
    assert err.value.diagnostic.code == "E0503"


def test_f32_values_round_to_32_bits():
    out = run_checked("""
        a: f32 = 0.1
        b = f32(0.2)
        print(a, b, a + b)
        xs: list[f32] = [0.1, 0.25]
        print(xs)
        print(0.1 + 0.2)
    """)
    assert out.splitlines() == ["0.1 0.2 0.3", "[0.1, 0.25]", "0.30000000000000004"]


def test_integer_literal_used_as_a_float_evaluates_to_a_float():
    assert run_checked("x: f64 = 1\nprint(x, x + 1, 2 * x)").splitlines() == ["1.0 2.0 2.0"]


def test_suffixed_literals_fix_the_type():
    assert run_checked("print(10u8, 1.5f32, 2f64, 0xFFu8)").splitlines() == ["10 1.5 2.0 255"]
