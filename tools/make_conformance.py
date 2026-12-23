"""Write tests/conformance/*.scep: small focused programs with `# expect` lines.

Each program below is one theme (precedence, integer edges, overflow, float formatting, aliasing,
evaluation order ...). The expected output is taken from the Python prototype, which is the
reference, and then reviewed by eye. Re-run this script only to add programs; commit the result.
`python tasks.py conformance` then requires BOTH the prototype and the compiled program to match.

Usage: python tools/make_conformance.py
"""

from __future__ import annotations

import os
import subprocess
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "tests" / "conformance"

# name -> (what it shows, program)
PROGRAMS: dict[str, tuple[str, str]] = {}


def prog(name: str, shows: str, source: str) -> None:
    PROGRAMS[name] = (shows, textwrap.dedent(source).strip("\n") + "\n")


# ---- operators and precedence ----

prog(
    "precedence_arith",
    "arithmetic precedence and associativity",
    r"""
def main():
    print(1 + 2 * 3, (1 + 2) * 3, 10 - 3 - 2, 2 ** 3 ** 2, -2 ** 2)
    print(7 // 2 * 2 + 7 % 2, 2 * 3 % 4, 100 // 10 // 3)
    print(1 + 2 << 3, 1 << 2 + 3, 6 & 3 | 8, 5 ^ 1 & 3)
    print(-3 + 5, - -3, ~7 + 1)
""",
)

prog(
    "precedence_logic",
    "not, and, or and comparisons",
    r"""
def f(x: i64) -> bool:
    return x > 0

def main():
    a = True
    b = False
    print(not a or b, not (a or b), a or b and False, a and not b)
    print((1 < 2) == True, f(1) != f(-1), 1 + 1 == 2 and 2 * 2 == 4)
    x = 5
    print(x > 3 and x < 10, x < 3 or x > 4, not x == 5)
""",
)

prog(
    "bitwise_ops",
    "shifts and bit operations on several widths",
    r"""
def main():
    a: u8 = 0b1010_1010
    b: u8 = 0x0F
    print(a & b, a | b, a ^ b, ~a, a >> 4, b << 4)
    c: i8 = -16
    print(c >> 2, ~c, c & 0x7F)
    d: u64 = 0
    print(~d, d - 0)
    e: i64 = 1
    print(e << 62, -e << 3, (-1024) >> 3)
""",
)

prog(
    "floor_div_mod",
    "// and % round toward minus infinity, % takes the divisor's sign",
    r"""
def main():
    print(-7 // 2, -7 % 2, 7 // -2, 7 % -2, -7 // -2, -7 % -2)
    print(7 // 2, 7 % 2, 0 // 5, 0 % 5, -1 // 5, -1 % 5)
    print(-7.5 // 2.0, -7.5 % 2.0, 7.5 // -2.0, 7.5 % -2.0)
    print(5.5 // 1.5, 5.5 % 1.5, 1e15 // 7.0, 0.0 // -3.0, -0.0 % 3.0)
    a: i8 = -128
    print(a // 3, a % 3, a // -128, a % -1)
""",
)

prog(
    "int_edges",
    "the smallest and largest value of every integer type",
    r"""
def main():
    print(-128i8, 127i8, -32768i16, 32767i16)
    print(-2147483648i32, 2147483647i32)
    print(-9223372036854775808, 9223372036854775807)
    print(0u8, 255u8, 65535u16, 4294967295u32, 18446744073709551615u64)
    x: i64 = 9223372036854775807
    y: i64 = -9223372036854775807
    print(x + y, x - 1, y - 1, x // 2, (-x) % 1000)
    z: u64 = 18446744073709551615
    print(z, z // 3, z % 10, z - 1)
""",
)

prog(
    "numeric_literals",
    "hex, binary, octal, underscores, exponents, suffixes",
    r"""
def main():
    print(0xFF, 0b1010, 0o777, 1_000_000, 0xdead_beef)
    print(1.5e3, 2.5e-3, 1e10, 1_0.5, 3.0)
    print(10u8, 100i16, 5u64, 2.5f32, 1e2f64, 3f32)
    x: f64 = 7
    y: f32 = 7
    print(x, y, x / 2, y / 2)
""",
)

prog(
    "unsigned_math",
    "u64 values above the i64 range",
    r"""
def main():
    a: u64 = 9223372036854775808
    b: u64 = 18446744073709551615
    print(a, b, b - a, a + 1, b // a, b % 1000, a * 1)
    print(a > 9223372036854775807, b >= a, a == 9223372036854775808)
    c: u32 = 4294967295
    print(c, c // 2, c - 4294967295)
    print(u64(255), u8(200), u16(65535), u32(1))
""",
)

# ---- overflow and other run-time errors ----

prog(
    "overflow_add_i64",
    "adding past the largest i64 stops the program",
    r"""
def main():
    x: i64 = 9223372036854775807
    print("before")
    y = x + 1
    print("after", y)
""",
)

prog(
    "overflow_mul_i32",
    "multiplication overflow in a 32-bit type",
    r"""
def main():
    x: i32 = 65536
    print(x * 32767)
    print(x * 32768)
""",
)

prog(
    "overflow_sub_u8",
    "an unsigned subtraction below zero",
    r"""
def main():
    x: u8 = 0
    print(x + 255)
    print(x - 1)
""",
)

prog(
    "overflow_neg_i8",
    "negating the most negative value",
    r"""
def main():
    x: i8 = -128
    print(-(x + 1))
    print(-x)
""",
)

prog(
    "overflow_pow",
    "integer ** that does not fit",
    r"""
def main():
    print(2 ** 62, 3 ** 39, (-2) ** 63, 7 ** 0, 0 ** 0, 1 ** 1000000)
    print(2 ** 63)
""",
)

prog(
    "overflow_shift",
    "a left shift that loses bits is an overflow",
    r"""
def main():
    x: u8 = 1
    print(x << 7)
    print(x << 8)
""",
)

prog(
    "overflow_abs",
    "abs of the most negative number",
    r"""
def main():
    x: i64 = -9223372036854775807
    print(abs(x), abs(-5), abs(2.5), abs(-0.0))
    y: i64 = -9223372036854775807 - 1
    print(abs(y))
""",
)

prog(
    "shift_amount",
    "a shift by 64 or more, or by a negative amount",
    r"""
def main():
    x: i64 = 1
    print(x >> 63, x << 62)
    n: i64 = 64
    print(x << n)
""",
)

prog(
    "negative_exponent",
    "an integer power with a negative exponent",
    r"""
def main():
    a: i64 = 2
    b: i64 = -1
    print(a ** 3)
    print(a ** b)
""",
)

prog(
    "float_power",
    "float powers, including the error cases",
    r"""
def main():
    print(2.0 ** 10, 2.0 ** -1, 4.0 ** 0.5, 0.0 ** 0.0, (-2.0) ** 3, 10.0 ** 15)
    x: f64 = -8.0
    y: f64 = 0.5
    print(x ** 3.0)
    print(x ** y)
""",
)

prog(
    "float_power_zero",
    "zero to a negative power",
    r"""
def main():
    a: f64 = 0.0
    b: f64 = -1.0
    print(a ** 2.0)
    print(a ** b)
""",
)

prog(
    "float_power_overflow",
    "a float power that does not fit a double",
    r"""
def main():
    a: f64 = 10.0
    print(a ** 300.0)
    print(a ** 400.0)
""",
)

prog(
    "div_zero_int",
    "integer division by zero",
    r"""
def main():
    a: i64 = 10
    b: i64 = 0
    print(a // 3)
    print(a // b)
""",
)

prog(
    "div_zero_float",
    "float division by zero is also an error",
    r"""
def main():
    a: f64 = 1.0
    print(a / 3.0)
    print(a / 0.0)
""",
)

prog(
    "mod_zero",
    "modulo by zero",
    r"""
def main():
    a: u8 = 7
    b: u8 = 0
    print(a % 4)
    print(a % b)
""",
)

prog(
    "index_too_big",
    "an index past the end of a list",
    r"""
def main():
    xs = [10, 20, 30]
    print(xs[2])
    i = 3
    print(xs[i])
""",
)

prog(
    "index_negative",
    "a negative index is an error (no wrap-around)",
    r"""
def main():
    xs = [10, 20, 30]
    i = -1
    print(xs[i])
""",
)

prog(
    "index_assign",
    "assigning outside a list, and with +=",
    r"""
def main():
    xs = [1, 2, 3]
    xs[2] = 9
    xs[0] += 5
    print(xs)
    xs[3] += 1
""",
)

prog(
    "index_empty",
    "indexing an empty list",
    r"""
def main():
    xs: list[str] = []
    xs.append("a")
    print(xs[0], len(xs))
    ys: list[str] = []
    print(ys[0])
""",
)

prog(
    "recursion_ok",
    "recursion 2000 calls deep works",
    r"""
def depth(n: i64) -> i64:
    if n == 0:
        return 0
    return 1 + depth(n - 1)

def main():
    print(depth(2000))
    print(depth(2400))
""",
)

prog(
    "stack_overflow",
    "recursion past 2500 calls is E0504",
    r"""
def forever(n: i64) -> i64:
    return forever(n + 1) + 1

def main():
    print("start")
    print(forever(0))
""",
)

prog(
    "convert_overflow",
    "a conversion that does not fit",
    r"""
def main():
    print(i8(127), i8(-128), u8(0), u8(255), i64(1e18))
    x = 300
    print(u8(x))
""",
)

prog(
    "convert_float_to_int",
    "float to int truncates toward zero",
    r"""
def main():
    print(i64(3.99), i64(-3.99), int(0.5), int(-0.5), i32(2147483647.0), u8(255.9))
    print(f64(7), f32(16777217), float(3), f64(i8(-5)))
    big = 1e19
    print(i64(big))
""",
)

prog(
    "convert_nonfinite",
    "converting infinity to an integer",
    r"""
def main():
    big = 1e308
    inf = big * 10.0
    print(inf, -inf)
    print(i64(inf))
""",
)

prog(
    "range_step_zero",
    "a range step of zero",
    r"""
def main():
    s = 1
    for i in range(0, 10, s):
        print(i)
        s = 0
    z = s
    for i in range(0, 10, z):
        print("never")
""",
)

prog(
    "sqrt_cases",
    "square roots, and the negative case",
    r"""
def main():
    print(sqrt(4.0), sqrt(2.0), sqrt(0.0), sqrt(1e300), sqrt(2.0f32))
    x: f64 = -1.0
    print(sqrt(x))
""",
)

prog(
    "grad_call",
    "a grad function can be made and stored (tests/native/ calls some)",
    r"""
def f(x: f64) -> f64:
    return x * x

def main():
    g = grad(f)
    print("made")
""",
)

# ---- floats ----

prog(
    "float_format",
    "how floats print: shortest round-trip, Python style",
    r"""
def main():
    print(0.0, -0.0, 1.0, 0.1, 100.0, 1e15, 1e16, 1.5e300)
    print(0.0001, 0.00001, 1.2345e-7, 123456.789, 0.1 + 0.2, 1.0 / 3.0)
    print(5e-324, 1.7976931348623157e308, 2.5, 1e22, 1e21, 123456789012345678.0)
    print(3.141592653589793, 2.718281828459045, 1e-5, 1e-4, 12345.678e3)
""",
)

prog(
    "float_f32",
    "f32 arithmetic rounds to 32 bits and prints with 32-bit digits",
    r"""
def main():
    a: f32 = 0.1
    b: f32 = 0.2
    print(a, b, a + b, a * b, 1.0 / 3.0f32, 16777216.0f32 + 1.0f32)
    c: f32 = 1.0
    print(c / 3, c * 1e30 * 1e30, f64(a), f64(a + b))
    xs: list[f32] = [0.1, 0.25, 1e-3]
    print(xs, len(xs))
    print(3.4028235e38f32, 1e-45f32, 123456789.0f32)
""",
)

prog(
    "float_special",
    "infinity and not-a-number",
    r"""
def main():
    big = 1e308
    inf = big * 10.0
    nan = inf - inf
    print(inf, -inf, nan, inf > 1e308, nan == nan, nan != nan, nan < 1.0)
    print(min(1.0, nan), max(1.0, nan), min(nan, 1.0), abs(-inf))
    zero = 0.0
    print(-zero, zero * -1.0, 1.0 * zero)
""",
)

prog(
    "float_loop_accumulate",
    "accumulating floats in a loop",
    r"""
def main():
    total = 0.0
    for i in range(1, 11):
        total += 0.1 * f64(i)
    print(total)
    x = 1.0
    for i in range(20):
        x = x * 1.1 - 0.05
    print(x)
""",
)

# ---- strings ----

prog(
    "string_escapes",
    "escapes, raw strings, and quoting inside lists",
    r"""
def main():
    print("tab\there", "quote\"inside", "back\\slash", "nl\nnext")
    print(r"raw\n stays \t raw", "", "|")
    print(["a\tb", "say \"hi\"", "back\\", "new\nline", "nul\0end"])
    s = "x\0y"
    print(len(s), s == "x\0y")
""",
)

prog(
    "string_ops",
    "concatenation, comparison, len and str()",
    r"""
def main():
    a = "apple"
    b = "banana"
    print(a + " " + b, a < b, a == "apple", a != b, b >= a, "" < "a", "a" < "ab")
    print(len(a), len(""), len(a + b))
    print(str(42) + "!", str(1.5) + "?", str(True), str(None) if False else "none")
    s = ""
    for i in range(5):
        s = s + str(i) + ","
    print(s, len(s))
""",
)

prog(
    "string_unicode",
    "len counts characters; text round-trips as UTF-8",
    r"""
def main():
    s = "héllo wörld"
    print(s, len(s))
    e = "日本語"
    print(e, len(e), e + "!", e < "日本語!", e == "日本語")
    print(["é", "日本"], "ñ" > "n")
""",
)

prog(
    "string_compare_order",
    "strings compare by code point",
    r"""
def main():
    print("Z" < "a", "a" < "B", "abc" < "abd", "abc" < "ab", "é" > "z", "10" < "9")
    words = ["pear", "Apple", "apple", "fig", ""]
    smallest = words[0]
    for w in words:
        smallest = w if w < smallest else smallest
    print(smallest == "", len(smallest))
""",
)

prog(
    "str_function",
    "str() of every kind of value",
    r"""
struct P:
    x: i64
    y: f64

enum Color:
    Red
    Rgb(i64, i64, i64)

def main():
    print(str(1), str(-5), str(2.5), str(True), str("s"), str(None))
    print(str([1, 2]), str(["a", "b"]), str(P(1, 2.0)), str(Color.Red), str(Color.Rgb(1, 2, 3)))
    o: Option[str] = Some("hi")
    print(str(o))
""",
)

# ---- printing composites ----

prog(
    "print_composites",
    "lists, structs, enums, Option and Result print like Python reprs",
    r"""
struct Point:
    x: f64
    y: f64

struct Team:
    name: str
    members: list[str]
    lead: Option[str]

enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Empty

def main():
    empty: list[i64] = []
    print([1, 2, 3], empty, [[1], [2, 3], []], ["a", "b"], [True, False], [1.5, 2.0])
    print(Point(1.0, 2.5), [Point(0.0, 0.0), Point(1.0, -1.0)])
    t = Team("core", ["ann", "bob"], Some("ann"))
    print(t)
    print(Shape.Circle(1.5), Shape.Rect(2.0, 3.0), Shape.Empty, [Shape.Empty, Shape.Circle(1.0)])
    o: Option[i64] = Some(3)
    n: Option[i64] = Nothing
    r: Result[i64, str] = Ok(1)
    e: Result[i64, str] = Err("bad")
    print(o, n, r, e, [o, n])
    nested: Option[Option[i64]] = Some(Some(2))
    print(nested)
    print()
    print("a", 1, 2.0, True, "b")
""",
)

prog(
    "print_f32_rules",
    "f32 prints with 32-bit digits only where the prototype knows the type",
    r"""
struct S:
    v: f32
    xs: list[f32]

def main():
    a: f32 = 0.1
    print(a, [a, 0.2], S(a, [a]), Some(a))
    ys: list[list[f32]] = [[0.1, 0.5], [1.5]]
    print(ys)
    print(str(a), str([a]))
""",
)

# ---- scoping, control flow ----

prog(
    "scoping_blocks",
    "variables live to the end of their block; sibling blocks may reuse names",
    r"""
def main():
    for i in range(3):
        x = i * 2
        print(x)
    for i in range(2):
        x = i + 100
        print(x)
    if True:
        y = 7
        print(y)
    if True:
        y = 8
        print(y)
    z = 1
    z = z + 1
    print(z)
""",
)

prog(
    "loops_nested",
    "break and continue in nested loops",
    r"""
def main():
    count = 0
    for i in range(5):
        if i == 1:
            continue
        for j in range(5):
            if j == 3:
                break
            if (i + j) % 2 == 0:
                continue
            count += 1
            print(i, j)
        if i == 3:
            break
    print(count)
    n = 0
    while True:
        n += 1
        if n < 3:
            continue
        if n > 5:
            break
        print("n", n)
""",
)

prog(
    "range_variants",
    "range with steps, negative steps and empty ranges",
    r"""
def main():
    for i in range(5):
        print(i)
    for i in range(2, 5):
        print(i)
    for i in range(0, 10, 3):
        print(i)
    for i in range(5, 0, -2):
        print(i)
    for i in range(3, 3):
        print("never")
    for i in range(5, 1):
        print("never")
    for i in range(1, 5, -1):
        print("never")
    n: u8 = 3
    for i in range(n):
        print(i + 250)
    m: i8 = 120
    for i in range(m, 127, 4):
        print(i)
    big: i64 = 9223372036854775800
    for i in range(big, 9223372036854775807, 3):
        print(i)
""",
)

prog(
    "range_unsigned",
    "range over unsigned types, including near the maximum",
    r"""
def main():
    top: u8 = 255
    count = 0
    for i in range(top):
        count += 1
    print(count)
    for i in range(250u8, top, 2):
        print(i)
    for i in range(18446744073709551610u64, 18446744073709551615u64):
        print(i)
    lo: u64 = 5
    for i in range(lo):
        print(i)
""",
)

prog(
    "for_snapshot",
    "a for loop walks over a snapshot of the list",
    r"""
def main():
    xs = [1, 2, 3]
    for x in xs:
        xs.append(x * 10)
        xs[0] = 99
        print(x)
    print(xs)
    for x in xs:
        if len(xs) < 12:
            xs.append(0)
    print(len(xs))
""",
)

prog(
    "ternary_chains",
    "conditional expressions nest to the right",
    r"""
def sign(x: i64) -> str:
    return "neg" if x < 0 else "zero" if x == 0 else "pos"

def main():
    print(sign(-5), sign(0), sign(9))
    a = 1
    b = 2.5 if a > 0 else 3
    print(b, 1 if a == 1 else 2, 10 if a > 5 else 20 if a > 0 else 30)
""",
)

prog(
    "short_circuit",
    "and / or evaluate the right side only when needed",
    r"""
def noisy(label: str, value: bool) -> bool:
    print("eval", label)
    return value

def main():
    print(noisy("a", False) and noisy("b", True))
    print(noisy("c", True) or noisy("d", False))
    print(noisy("e", True) and noisy("f", True))
    print(noisy("g", False) or noisy("h", False))
    print(not noisy("i", True) or noisy("j", True) and noisy("k", False))
""",
)

# ---- evaluation order ----

prog(
    "eval_order_calls",
    "arguments and operands are evaluated left to right",
    r"""
def t(n: i64) -> i64:
    print("t", n)
    return n

def add3(a: i64, b: i64, c: i64) -> i64:
    return a * 100 + b * 10 + c

def main():
    print(add3(t(1), t(2), t(3)))
    print(t(1) + t(2) * t(3) - t(4))
    xs = [t(7), t(8), t(9)]
    print(xs[t(1)] + t(100))
    print(t(5) if t(1) > 0 else t(6))
""",
)

prog(
    "eval_order_assign",
    "the value is evaluated before the target's parts",
    r"""
def t(n: i64) -> i64:
    print("t", n)
    return n

def lst(xs: list[i64]) -> list[i64]:
    print("list")
    return xs

def main():
    xs = [0, 0, 0]
    lst(xs)[t(1)] = t(50)
    lst(xs)[t(2)] += t(5)
    print(xs)
    xs[t(0)] = xs[t(1)] + t(1)
    print(xs)
""",
)

# ---- structs, lists, aliasing ----

prog(
    "struct_aliasing",
    "structs are references: q = p makes two names for one object",
    r"""
struct Box:
    value: i64
    tags: list[str]

def bump(b: Box):
    b.value += 1
    b.tags.append("bumped")

def main():
    p = Box(1, [])
    q = p
    q.value = 5
    print(p.value, q.value)
    bump(p)
    print(q.value, q.tags, p.tags)
    r = Box(1, [])
    print(r.value, p.value)
    items = [p, r]
    for b in items:
        b.value *= 10
    print(p.value, r.value)
""",
)

prog(
    "list_aliasing",
    "lists are references too",
    r"""
def push(xs: list[i64], n: i64):
    xs.append(n)

def main():
    a = [1, 2]
    b = a
    b.append(3)
    push(a, 4)
    print(a, b, len(a))
    c = [a, b]
    c[0][0] = 100
    print(a, b, c)
    d: list[list[i64]] = []
    d.append([])
    d[0].append(7)
    d.append(d[0])
    d[1].append(8)
    print(d)
""",
)

prog(
    "struct_defaults",
    "default values are evaluated at each construction, after the arguments",
    r"""
def make(label: str, n: i64) -> i64:
    print("make", label)
    return n

struct Config:
    a: i64 = make("a", 1)
    b: i64 = make("b", 2)
    names: list[str] = []
    scale: f64 = 1

def main():
    c1 = Config()
    c1.names.append("x")
    c2 = Config(b=make("arg", 20))
    print(c1.names, c2.names, c1.a, c2.b, c2.scale)
    c3 = Config(make("pos", 10), names=["n"], scale=2.5)
    print(c3.a, c3.b, c3.names, c3.scale)
""",
)

prog(
    "struct_nested_methods",
    "structs holding structs and lists, with methods",
    r"""
struct Vec2:
    x: f64
    y: f64

    def add(self, o: Vec2) -> Vec2:
        return Vec2(self.x + o.x, self.y + o.y)

    def scale(self, k: f64):
        self.x *= k
        self.y *= k

struct Body:
    pos: Vec2
    vel: Vec2
    trail: list[Vec2]

    def step(self):
        self.pos = self.pos.add(self.vel)
        self.trail.append(self.pos)

def main():
    b = Body(Vec2(0.0, 0.0), Vec2(1.5, -0.5), [])
    for i in range(3):
        b.step()
        b.vel.scale(0.5)
    print(b.pos, b.vel)
    print(b.trail)
    print(len(b.trail), b.trail[2].x)
""",
)

prog(
    "aug_assign_all",
    "every augmented operator on names, items and fields",
    r"""
struct C:
    n: i64
    f: f64

def main():
    x = 100
    x += 5
    x -= 3
    x *= 2
    x //= 7
    x %= 20
    x **= 2
    print(x)
    xs = [10, 20, 30]
    xs[0] += 1
    xs[1] -= 1
    xs[2] *= 3
    xs[0] //= 2
    xs[1] %= 7
    print(xs)
    c = C(5, 1.5)
    c.n += 1
    c.n *= 4
    c.n **= 2
    c.f /= 2.0
    c.f -= 0.25
    c.f **= 2.0
    print(c)
    f = 7.5
    f //= 2.0
    f %= 2.0
    print(f)
""",
)

prog(
    "lists_basic",
    "append, len, indexing, nested lists, lists of strings",
    r"""
def main():
    xs: list[i64] = []
    for i in range(10):
        xs.append(i * i)
    print(xs, len(xs), xs[9], xs[0])
    names = ["ann", "bob"]
    names.append("cy")
    total = 0
    for n in names:
        total += len(n)
    print(names, total)
    grid = [[0, 0, 0], [0, 0, 0]]
    for r in range(2):
        for c in range(3):
            grid[r][c] = r * 3 + c
    print(grid, grid[1][2])
    big: list[i64] = []
    for i in range(1000):
        big.append(i)
    s = 0
    for v in big:
        s += v
    print(s, len(big))
""",
)

# ---- enums, match, Option, Result ----

prog(
    "match_enum_payloads",
    "match on an enum with payloads of different sizes",
    r"""
enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Tri(f64, f64, f64)
    Empty

def area(s: Shape) -> f64:
    match s:
        case Circle(r):
            return 3.0 * r * r
        case Rect(w, h):
            return w * h
        case Tri(a, b, _):
            return a * b / 2.0
        case Empty:
            return 0.0

def name(s: Shape) -> str:
    match s:
        case Shape.Circle(_):
            return "circle"
        case Shape.Rect(_, _):
            return "rect"
        case _:
            return "other"

def main():
    shapes = [Shape.Circle(2.0), Shape.Rect(3.0, 4.0), Shape.Tri(3.0, 4.0, 5.0), Shape.Empty]
    for s in shapes:
        print(name(s), area(s))
""",
)

prog(
    "match_literals",
    "match on integers, strings and bools",
    r"""
def describe(n: i64) -> str:
    match n:
        case 0:
            return "zero"
        case 1:
            return "one"
        case -1:
            return "minus one"
        case 9223372036854775807:
            return "max"
        case _:
            return "many"

def cmd(s: str) -> i64:
    match s:
        case "go":
            return 1
        case "stop":
            return 2
        case "":
            return 3
        case other:
            return len(other)

def flag(b: bool) -> str:
    match b:
        case True:
            return "yes"
        case False:
            return "no"

def main():
    for n in [0, 1, -1, 5, 9223372036854775807]:
        print(describe(n))
    print(cmd("go"), cmd("stop"), cmd(""), cmd("hello"))
    print(flag(True), flag(1 > 2))
""",
)

prog(
    "match_option_result",
    "Option and Result, nested, with bindings",
    r"""
def first(xs: list[i64]) -> Option[i64]:
    if len(xs) == 0:
        return Nothing
    return Some(xs[0])

def parse(s: str) -> Result[i64, str]:
    if s == "one":
        return Ok(1)
    if s == "two":
        return Ok(2)
    return Err("unknown: " + s)

def nested(n: i64) -> Option[Option[i64]]:
    if n == 0:
        return Nothing
    if n == 1:
        return Some(Nothing)
    return Some(Some(n))

def main():
    for xs in [[7, 8], []]:
        match first(xs):
            case Some(v):
                print("first", v)
            case Nothing:
                print("empty")
    for s in ["one", "two", "three"]:
        match parse(s):
            case Ok(n):
                print("ok", n)
            case Err(m):
                print("err", m)
    for n in [0, 1, 5]:
        match nested(n):
            case Some(inner):
                match inner:
                    case Some(v):
                        print("deep", v)
                    case Nothing:
                        print("inner nothing")
            case Nothing:
                print("outer nothing")
""",
)

prog(
    "match_binding_whole",
    "a lone name binds the whole value; first matching case wins",
    r"""
enum E:
    A
    B(i64)

def f(e: E) -> str:
    match e:
        case A:
            return "a"
        case whole:
            return "other"

def g(x: i64) -> i64:
    match x:
        case 1:
            return 10
        case n:
            return n + 1
        case 2:
            return 99

def main():
    print(f(E.A), f(E.B(1)))
    print(g(1), g(2), g(5))
""",
)

prog(
    "recursive_enum",
    "an enum that contains itself",
    r"""
enum Expr:
    Num(i64)
    Add(Expr, Expr)
    Mul(Expr, Expr)
    Neg(Expr)

def eval(e: Expr) -> i64:
    match e:
        case Num(n):
            return n
        case Add(a, b):
            return eval(a) + eval(b)
        case Mul(a, b):
            return eval(a) * eval(b)
        case Neg(a):
            return -eval(a)

def main():
    e = Expr.Add(Expr.Num(2), Expr.Mul(Expr.Num(3), Expr.Neg(Expr.Num(4))))
    print(eval(e))
    print(e)
""",
)

prog(
    "enum_in_collections",
    "enums inside structs and lists",
    r"""
enum Kind:
    Plain
    Tagged(str)

struct Item:
    kind: Kind
    qty: i64

def label(k: Kind) -> str:
    match k:
        case Plain:
            return "plain"
        case Tagged(t):
            return "tagged:" + t

def main():
    items = [Item(Kind.Plain, 1), Item(Kind.Tagged("x"), 2)]
    for it in items:
        print(label(it.kind), it.qty)
    kinds: list[Kind] = []
    for it in items:
        kinds.append(it.kind)
    print(kinds)
""",
)

# ---- functions, constants, misc ----

prog(
    "constants_globals",
    "constants: plain literals and computed values",
    r"""
LIMIT: i64 = 10
RATE: f64 = 0.25
NAME: str = "scepter"
NEG: i64 = -5
SMALL: u8 = 200
ITEMS: list[i64] = [1, 2, 3]
TOTAL: i64 = len(ITEMS) * LIMIT

def main():
    print(LIMIT, RATE, NAME, NEG, SMALL, ITEMS, TOTAL)
    s = 0
    for i in range(LIMIT):
        s += i
    print(s, RATE * 4.0, NAME + "!", SMALL + 55)
""",
)

prog(
    "functions_recursion",
    "recursion, mutual recursion, early returns",
    r"""
def fib(n: i64) -> i64:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

def is_even(n: i64) -> bool:
    if n == 0:
        return True
    return is_odd(n - 1)

def is_odd(n: i64) -> bool:
    if n == 0:
        return False
    return is_even(n - 1)

def gcd(a: i64, b: i64) -> i64:
    while b != 0:
        t = a % b
        a = b
        b = t
    return a

def main():
    print(fib(20), is_even(10), is_odd(7), is_even(7), gcd(48, 18), gcd(17, 5))
""",
)

prog(
    "pipe_operator",
    "the pipe passes the left value as the first argument",
    r"""
def double(x: f64) -> f64:
    return x * 2.0

def add(x: f64, y: f64) -> f64:
    return x + y

def clamp(x: f64, lo: f64, hi: f64) -> f64:
    return min(max(x, lo), hi)

def main():
    print(3.0 |> double |> double)
    print(1.0 |> add(2.0) |> double)
    print(10.0 |> clamp(0.0, 5.0), -3.0 |> clamp(0.0, 5.0))
    xs = [1.5, 2.5]
    print(xs[0] |> double, len(xs) |> f64 |> double)
""",
)

prog(
    "min_max",
    "min and max keep the first argument unless the second is strictly better",
    r"""
def main():
    print(min(3, 5), max(3, 5), min(-1, -2), max(2.5, 2.4), min(7u8, 3u8))
    print(min(1.0, 1.0), max(0.0, -0.0), min(0.0, -0.0))
    x: i8 = -128
    print(min(x, 5), max(x, 5))
""",
)

prog(
    "bool_logic",
    "bools compare and print as True and False",
    r"""
def main():
    t = True
    f = False
    print(t == t, t == f, t != f, f == f)
    print(t and f, t or f, not t, not f)
    xs = [True, False]
    print(xs, xs[0] and xs[1])
    b = 1 < 2
    print(b, str(b), b == True)
""",
)

prog(
    "comptime_par_for",
    "comptime blocks run like ordinary code; par for writes out[i] (tests/par/ has more)",
    r"""
def main():
    parts = [0, 0, 0, 0]
    par for i in range(4):
        parts[i] = i
    total = 0
    for p in parts:
        total += p
    print(total)
    comptime:
        print("block")
        k = 3
        print(k)
    comptime:
        k = 4
        print(k)
""",
)

prog(
    "shadow_free_params",
    "parameters are locals; reassigning them does not affect the caller",
    r"""
def change(n: i64, xs: list[i64], s: str) -> i64:
    n += 1
    xs.append(n)
    s = s + "!"
    return n

def main():
    a = 1
    xs = [0]
    s = "hi"
    print(change(a, xs, s), a, xs, s)
""",
)

prog(
    "int_types_mix",
    "arithmetic in every integer width",
    r"""
def main():
    a: i8 = 100
    b: i16 = 30000
    c: i32 = 2000000000
    d: u16 = 60000
    e: u32 = 4000000000
    print(a + 27, b + 2767, c + 147483647, d + 5535, e + 294967295)
    print(a // 3, b % 7, c // -3, d % 7, e // 3)
    print(a * 1, b - 30000, c - c, d - d, e % e)
    print(i64(a) * i64(b) * i64(c), u64(e) * u64(e))
""",
)

prog(
    "tensor_types_parse",
    "tensor annotations and a model are accepted and never run",
    r"""
model Net:
    w: Tensor[f32, 784, 10]
    b: Tensor[f32, 10]

    def forward(self, x: Tensor[f32, B, 784]) -> Tensor[f32, B, 10]:
        return x @ self.w + self.b

def main():
    print("tensors are syntax only in v0")
""",
)


def capture(name: str, source: str) -> tuple[int, str, str]:
    tmp = OUT / f"_tmp_{name}.scep"
    tmp.write_text(source, encoding="utf-8", newline="\n")
    env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
    try:
        p = subprocess.run(
            [sys.executable, "-m", "scepter_proto", "run", tmp.relative_to(ROOT).as_posix()],
            cwd=ROOT,
            input="".join(
                line.split("stdin:", 1)[1].removeprefix(" ") + chr(10)
                for line in source.splitlines()
                if line.lstrip().startswith("# stdin:")
            ),
            capture_output=True,
            text=True,
            encoding="utf-8",
            env=env,
            timeout=60,
        )
    finally:
        tmp.unlink(missing_ok=True)
    return p.returncode, p.stdout.replace("\r\n", "\n"), p.stderr.replace("\r\n", "\n")


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.scep"):
        old.unlink()
    bad = 0
    for i, (name, (shows, source)) in enumerate(PROGRAMS.items(), start=1):
        code, stdout, stderr = capture(name, source)
        lines = [
            f"# Shows: {shows}.",
            "# Expected output comes from the Python prototype (the reference).",
            "",
        ]
        body = source.rstrip("\n").split("\n") + [""]
        for line in stdout.splitlines():
            body.append(f"# expect: {line}")
        if code == 70:
            err = [part for part in stderr.split("error[")[1:2]][0][:5]
            body.append(f"# expect runtime error[{err}]")
        elif code == 65:
            for part in stderr.split("error[")[1:]:
                body.append(f"# expect error[{part[:5]}]")
        elif code != 0:
            print(f"!! {name}: the prototype exited with {code}:\n{stderr}", file=sys.stderr)
            bad += 1
            continue
        text = "\n".join(lines + body) + "\n"
        (OUT / f"{i:02d}_{name}.scep").write_text(text, encoding="utf-8", newline="\n")
    exe = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
    subprocess.run([str(exe), "fmt", str(OUT)], check=True)  # `python tasks.py check` wants that
    print(f"make_conformance: wrote {len(PROGRAMS) - bad} programs to {OUT.relative_to(ROOT)}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
