"""Interpreter tests (milestones M3 and M4). They run small programs and check what they print.

They use the interpreter directly, without the type checker, so each program must be valid on
its own. (The checker has its own tests in test_checker.py.)
"""

import io
import textwrap

import pytest
from scepter_proto.diagnostics import RuntimeFailure
from scepter_proto.interpreter import interpret
from scepter_proto.lexer import lex
from scepter_proto.parser import parse
from scepter_proto.source import Source


def program(body: str, defs: str = "") -> str:
    """A whole program: optional definitions, then `main` with `body` indented inside it."""
    body = textwrap.indent(textwrap.dedent(body).strip("\n"), "    ")
    return textwrap.dedent(defs).strip("\n") + "\n\ndef main():\n" + body + "\n"


def run_source(text: str) -> str:
    source = Source("t.scep", text)
    out = io.StringIO()
    interpret(parse(lex(source), source), out)
    return out.getvalue()


def run(body: str, defs: str = "") -> list[str]:
    return run_source(program(body, defs)).splitlines()


def fails(body: str, defs: str = "") -> str:
    """Run a program that must stop with a runtime error; return the error code."""
    with pytest.raises(RuntimeFailure) as err:
        run_source(program(body, defs))
    return err.value.diagnostic.code


# ---- numbers and operators ----


@pytest.mark.parametrize(
    ("expr", "expected"),
    [
        ("1 + 2 * 3", "7"),
        ("(1 + 2) * 3", "9"),
        ("10 - 4 - 3", "3"),
        ("7 // 2", "3"),
        ("-7 // 2", "-4"),  # floor division rounds toward minus infinity
        ("7 % 3", "1"),
        ("-7 % 3", "2"),  # the sign of % follows the divisor
        ("2 ** 10", "1024"),
        ("2 ** 3 ** 2", "512"),
        ("-2 ** 2", "-4"),
        ("7 / 2.0", "3.5"),
        ("7.0 // 2.0", "3.0"),
        ("0.5 ** 2", "0.25"),
        ("6 & 3, 6 | 3, 6 ^ 3", "2 7 5"),
        ("1 << 4, 256 >> 2, ~5", "16 64 -6"),
        ("1 < 2, 2 <= 2, 3 > 4, 3 >= 4, 1 == 1, 1 != 1", "True True False False True False"),
        ('"a" + "b"', "ab"),
        ('"abc" < "abd"', "True"),
        ("not True", "False"),
    ],
)
def test_expression_values(expr, expected):
    assert run(f"print({expr})") == [expected]


def test_integer_division_and_modulo_by_zero():
    assert fails("print(1 // 0)") == "E0501"
    assert fails("print(1 % 0)") == "E0501"
    assert fails("print(1.0 / 0.0)") == "E0501"


def test_bad_power_and_shift():
    assert fails("print(2 ** -1)") == "E0505"
    assert fails("print(1 << 64)") == "E0505"
    assert fails("print(0.0 ** -1.0)") == "E0501"


def test_and_or_short_circuit():
    defs = """
    def noisy(v: bool) -> bool:
        print("evaluated")
        return v
    """
    assert run("x = False and noisy(True)\nprint(x)", defs) == ["False"]
    assert run("x = True or noisy(False)\nprint(x)", defs) == ["True"]
    assert run("x = True and noisy(True)\nprint(x)", defs) == ["evaluated", "True"]


def test_ternary_only_evaluates_the_chosen_branch():
    defs = "def boom() -> i64:\n    return 1 // 0\n"
    assert run("print(5 if True else boom())", defs) == ["5"]


# ---- variables and blocks ----


def test_variables_and_augmented_assignment():
    body = """
    x = 10
    x += 5
    x -= 3
    x *= 2
    x //= 5
    x **= 2
    x %= 7
    print(x)
    """
    assert run(body) == ["2"]  # ((10+5-3)*2 // 5) = 4, 4**2 = 16, 16 % 7 = 2


def test_assignment_to_list_items_and_struct_fields_keeps_one_evaluation():
    defs = """
    def next(xs: list[i64]) -> i64:
        xs.append(0)
        return len(xs) - 2
    """
    body = """
    xs = [10, 20, 30]
    xs[next(xs)] += 1
    print(xs)
    """
    # next() is called once, returns 2 and appends a 0: 30 becomes 31
    assert run(body, defs) == ["[10, 20, 31, 0]"]


def test_constants_are_available_in_functions():
    assert run("print(LIMIT + 1)", "LIMIT: i64 = 41") == ["42"]


# ---- control flow ----


def test_if_elif_else():
    body = """
    for n in range(4):
        if n == 0:
            print("zero")
        elif n == 1:
            print("one")
        elif n == 2:
            print("two")
        else:
            print("many")
    """
    assert run(body) == ["zero", "one", "two", "many"]


def test_while_with_break_and_continue():
    body = """
    n = 0
    while True:
        n += 1
        if n == 2:
            continue
        if n > 4:
            break
        print(n)
    """
    assert run(body) == ["1", "3", "4"]


def test_range_forms():
    body = """
    for i in range(3):
        print(i)
    for i in range(2, 4):
        print(i)
    for i in range(10, 0, -4):
        print(i)
    """
    assert run(body) == ["0", "1", "2", "2", "3", "10", "6", "2"]


def test_range_with_zero_step():
    assert fails("for i in range(0, 5, 0):\n    print(i)") == "E0505"


def test_break_only_leaves_the_inner_loop():
    body = """
    for i in range(2):
        for j in range(3):
            if j == 1:
                break
            print(i, j)
    """
    assert run(body) == ["0 0", "1 0"]


def test_for_over_a_list_iterates_a_copy():
    body = """
    xs = [1, 2]
    for x in xs:
        xs.append(x * 10)
    print(xs)
    """
    assert run(body) == ["[1, 2, 10, 20]"]


def test_par_for_and_comptime_run_like_ordinary_code():
    body = """
    out = [0, 0]
    par for i in range(2):
        out[i] = i * 10
    print(out)
    comptime:
        print("block")
    """
    assert run(body) == ["[0, 10]", "block"]


# ---- functions ----


def test_functions_recursion_and_forward_references():
    defs = """
    def is_even(n: i64) -> bool:
        if n == 0:
            return True
        return is_odd(n - 1)

    def is_odd(n: i64) -> bool:
        if n == 0:
            return False
        return is_even(n - 1)

    def fact(n: i64) -> i64:
        if n <= 1:
            return 1
        return n * fact(n - 1)
    """
    assert run("print(is_even(10), is_odd(10), fact(10))", defs) == ["True False 3628800"]


def test_a_function_without_a_return_value_gives_none():
    defs = "def nothing():\n    pass\n"
    assert run("print(nothing())", defs) == ["None"]


def test_return_leaves_loops_and_nested_blocks():
    defs = """
    def first_big(xs: list[i64]) -> i64:
        for x in xs:
            if x > 10:
                return x
        return -1
    """
    assert run("print(first_big([1, 20, 30]), first_big([1]))", defs) == ["20 -1"]


def test_integer_value_stored_in_a_float_slot_becomes_a_float():
    defs = "def half(x: f64) -> f64:\n    return x / 2\n"
    assert run("print(half(3))", defs) == ["1.5"]
    assert run("x: f64 = 2\nprint(x)") == ["2.0"]


def test_infinite_recursion_is_a_stack_overflow_error():
    assert (
        fails("print(forever(1))", "def forever(n: i64) -> i64:\n    return forever(n + 1)")
        == "E0504"
    )


def test_a_program_without_main():
    with pytest.raises(RuntimeFailure) as err:
        run_source("def helper():\n    pass\n")
    assert err.value.diagnostic.code == "E0304"


# ---- lists ----


def test_list_operations():
    body = """
    xs = [3, 1, 2]
    xs.append(9)
    xs[0] = 7
    print(xs, len(xs), xs[3])
    grid = [[1, 2], [3, 4]]
    grid[1][0] = 30
    print(grid)
    """
    assert run(body) == ["[7, 1, 2, 9] 4 9", "[[1, 2], [30, 4]]"]


def test_lists_are_shared_not_copied():
    assert run("a = [1]\nb = a\nb.append(2)\nprint(a)") == ["[1, 2]"]


def test_index_out_of_range():
    assert fails("print([1, 2][2])") == "E0502"
    assert fails("print([1, 2][-1])") == "E0502"  # no negative indexing
    assert fails("xs = [1]\nxs[5] = 0") == "E0502"


# ---- printing ----


def test_print_formats():
    body = """
    print(1, 2.5, True, None, "text")
    print([1, 2], ["a", "b"], [True])
    print(1.0, 100.0, 1e-5, 0.1 + 0.2, 1e16)
    print()
    print(str(42) + "!")
    """
    assert run(body) == [
        "1 2.5 True None text",
        '[1, 2] ["a", "b"] [True]',
        "1.0 100.0 1e-05 0.30000000000000004 1e+16",
        "",
        "42!",
    ]


def test_builtin_functions():
    body = """
    print(len("héllo"), len([1, 2, 3]))
    print(abs(-4), abs(-2.5), min(3, 2), max(3, 2), min(1.5, 2.5))
    print(sqrt(16.0), sqrt(2.0))
    print(i64(3.9), i64(-3.9), f64(3), u8(200), i32(7))
    print(int(2.0), float(2))
    """
    assert run(body) == [
        "5 3",
        "4 2.5 2 3 1.5",
        "4.0 1.4142135623730951",
        "3 -3 3.0 200 7",
        "2 2.0",
    ]


def test_sqrt_of_a_negative_number_and_conversion_overflow():
    assert fails("print(sqrt(-1.0))") == "E0505"
    assert fails("print(u8(300))") == "E0503"
    assert fails("print(i8(-129))") == "E0503"


def test_runtime_error_points_at_the_expression():
    with pytest.raises(RuntimeFailure) as err:
        run_source("def main():\n    x = 1\n    print(x // 0)\n")
    span = err.value.diagnostic.span
    assert (span.line, span.col) == (3, 11)


# ================= milestone M4: structs, methods, enums, match, lists =================

POINT = """
    struct Point:
        x: f64
        y: f64
"""

SHAPE = """
    enum Shape:
        Circle(f64)
        Rect(f64, f64)
        Empty
"""


def test_struct_construction_by_position_keyword_and_default():
    defs = """
    struct Config:
        size: i64
        scale: f64 = 1.5
        name: str = "cfg"
    """
    body = """
    a = Config(1)
    b = Config(2, 3.0, "b")
    c = Config(name="c", size=4)
    print(a)
    print(b)
    print(c)
    """
    assert run(body, defs) == [
        'Config(size=1, scale=1.5, name="cfg")',
        'Config(size=2, scale=3.0, name="b")',
        'Config(size=4, scale=1.5, name="c")',
    ]


def test_struct_fields_read_write_and_augmented_assignment():
    body = """
    p = Point(1.0, 2.0)
    p.x = 5.0
    p.y *= 3.0
    print(p.x, p.y)
    """
    assert run(body, POINT) == ["5.0 6.0"]


def test_structs_are_references():
    body = """
    p = Point(1.0, 2.0)
    q = p
    q.x = 9.0
    pts = [p]
    pts[0].y = 7.0
    print(p)
    """
    assert run(body, POINT) == ["Point(x=9.0, y=7.0)"]


def test_a_default_is_evaluated_for_every_construction():
    defs = """
    struct Bag:
        items: list[i64] = []
    """
    body = """
    a = Bag()
    b = Bag()
    a.items.append(1)
    print(a.items, b.items)
    """
    assert run(body, defs) == ["[1] []"]


def test_nested_structs_print_inside_out():
    defs = (
        POINT
        + """
    struct Segment:
        a: Point
        b: Point
    """
    )
    body = "print(Segment(Point(0.0, 0.0), Point(1.0, 2.0)))"
    assert run(body, defs) == ["Segment(a=Point(x=0.0, y=0.0), b=Point(x=1.0, y=2.0))"]


def test_methods_use_and_change_self():
    defs = """
    struct Counter:
        n: i64 = 0

        def bump(self, by: i64) -> i64:
            self.n += by
            return self.n

        def twice(self) -> i64:
            self.bump(1)
            return self.bump(1)
    """
    assert run("c = Counter()\nprint(c.twice(), c.n)", defs) == ["2 2"]


def test_a_method_can_build_another_struct():
    defs = """
    struct V:
        x: f64

        def doubled(self) -> V:
            return V(self.x * 2.0)
    """
    assert run("print(V(1.5).doubled().doubled())", defs) == ["V(x=6.0)"]


def test_model_runs_like_a_struct():
    defs = """
    model Net:
        w: f64

        def forward(self, x: f64) -> f64:
            return self.w * x
    """
    assert run("print(Net(2.0).forward(4.0))", defs) == ["8.0"]


def test_enum_values_and_printing():
    body = """
    print(Shape.Circle(1.0), Shape.Rect(1.0, 2.0), Shape.Empty)
    print([Shape.Empty])
    """
    assert run(body, SHAPE) == [
        "Shape.Circle(1.0) Shape.Rect(1.0, 2.0) Shape.Empty",
        "[Shape.Empty]",
    ]


def test_match_binds_payloads_and_takes_the_first_case_that_fits():
    defs = (
        SHAPE
        + """
    def describe(s: Shape) -> str:
        match s:
            case Shape.Circle(r):
                return "circle " + str(r)
            case Rect(w, _):
                return "rect, width " + str(w)
            case _:
                return "something else"
    """
    )
    body = (
        "print(describe(Shape.Circle(2.0)), describe(Shape.Rect(3.0, 4.0)), describe(Shape.Empty))"
    )
    assert run(body, defs) == ["circle 2.0 rect, width 3.0 something else"]


def test_match_on_numbers_strings_and_bools():
    defs = """
    def f(n: i64) -> str:
        match n:
            case 0:
                return "zero"
            case -3:
                return "minus three"
            case other:
                return "n=" + str(other)

    def g(s: str, b: bool) -> str:
        match s:
            case "hi":
                match b:
                    case True:
                        return "hi true"
                    case False:
                        return "hi false"
            case _:
                return "other"
        return ""
    """
    body = 'print(f(0), f(-3), f(8))\nprint(g("hi", True), g("hi", False), g("yo", True))'
    assert run(body, defs) == ["zero minus three n=8", "hi true hi false other"]


def test_a_lone_name_is_a_variant_when_the_enum_has_one_and_a_binding_otherwise():
    defs = (
        SHAPE
        + """
    def f(s: Shape) -> str:
        match s:
            case Empty:
                return "empty variant"
            case whole:
                return "bound " + str(whole)
    """
    )
    assert run("print(f(Shape.Empty))\nprint(f(Shape.Circle(1.0)))", defs) == [
        "empty variant",
        "bound Shape.Circle(1.0)",
    ]


def test_option_and_result():
    defs = """
    def first(xs: list[i64]) -> Option[i64]:
        if len(xs) == 0:
            return Nothing
        return Some(xs[0])

    def safe_div(a: i64, b: i64) -> Result[i64, str]:
        if b == 0:
            return Err("zero")
        return Ok(a // b)
    """
    body = """
    print(first([4, 5]), first([]), safe_div(7, 2), safe_div(1, 0))
    match first([9]):
        case Some(v):
            print("got", v)
        case Nothing:
            print("none")
    match safe_div(1, 0):
        case Ok(v):
            print("ok", v)
        case Err(e):
            print("error", e)
    """
    assert run(body, defs) == ['Some(4) Nothing Ok(3) Err("zero")', "got 9", "error zero"]


def test_match_without_a_fitting_case_is_a_runtime_error():
    # The type checker rejects this program (E0405); without it the interpreter still refuses.
    assert fails("match 5:\n    case 1:\n        print(1)") == "E0405"


def test_nested_lists_and_lists_of_structs():
    body = """
    grid = [[0, 0], [0, 0]]
    for i in range(2):
        for j in range(2):
            grid[i][j] = i * 2 + j
    print(grid, len(grid[0]))
    pts = [Point(1.0, 2.0), Point(3.0, 4.0)]
    total = 0.0
    for p in pts:
        total += p.x + p.y
    print(total)
    """
    assert run(body, POINT) == ["[[0, 1], [2, 3]] 2", "10.0"]


def test_a_function_can_change_a_list_it_was_given():
    defs = "def fill(xs: list[i64], n: i64):\n    for i in range(n):\n        xs.append(i * i)\n"
    assert run("xs = [100]\nfill(xs, 4)\nprint(xs)", defs) == ["[100, 0, 1, 4, 9]"]


def test_strings_in_data():
    body = """
    names = ["ada", "alan"]
    out = ""
    for n in names:
        out += n + ";"
    print(out, len(out))
    print(names)
    """
    assert run(body) == ["ada;alan; 9", '["ada", "alan"]']


def test_bitwise_not_stays_inside_an_unsigned_type():
    # Needs the checker's types, so run the whole pipeline.
    from scepter_proto.checker import check

    nl = chr(10)
    text = "def main():" + nl + "    a: u8 = 5" + nl + "    print(~a)" + nl + "    b: i8 = 5" + nl
    text += "    print(~b)" + nl + "    c: u64 = 0" + nl + "    print(~c)" + nl
    source = Source("t.scep", text)
    module = parse(lex(source), source)
    check(module, source)
    out = io.StringIO()
    interpret(module, out)
    assert out.getvalue().splitlines() == ["250", "-6", "18446744073709551615"]
