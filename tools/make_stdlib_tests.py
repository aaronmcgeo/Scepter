# ruff: noqa: E501  (the long lines are Scepter test programs inside strings)
"""Write tests/stdlib/*.sct: one or more programs per standard-library module.

Expected output comes from the Python prototype, like tools/make_conformance.py (whose helpers
this script reuses); `python tasks.py conformance` then requires the compiled programs to match.
`# stdin:` lines in a program are its standard input.

Usage: python tools/make_stdlib_tests.py
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_conformance as mc  # noqa: E402

mc.OUT = mc.ROOT / "tests" / "stdlib"
mc.PROGRAMS.clear()
prog = mc.prog

prog(
    "math",
    "std.math: constants, trigonometry, logarithms, rounding",
    r"""
import std.math
from std.math import PI, floor, ceil, round, trunc

def main():
    print(PI, std.math.E, std.math.TAU)
    print(std.math.sin(PI / 6.0), std.math.cos(0.0), std.math.tan(PI / 4.0))
    print(std.math.atan2(1.0, 1.0), std.math.asin(1.0), std.math.acos(1.0), std.math.atan(1.0))
    print(std.math.exp(1.0), std.math.log(std.math.E), std.math.log10(1000.0), std.math.log2(8.0))
    print(std.math.log(0.0), std.math.is_nan(std.math.log(-1.0)), std.math.is_inf(std.math.exp(1000.0)))
    print(floor(-2.5), ceil(-2.5), round(2.5), round(-2.5), round(2.4), trunc(-2.7))
    print(std.math.pow(2.0, 10.0), std.math.hypot(3.0, 4.0), std.math.clamp(5.0, 0.0, 1.0))
    print(std.math.gcd(84, -36), std.math.square(1.5), sqrt(2.0), abs(-3), min(2, 7), max(2.5, 1.0))
""",
)

prog(
    "string_search",
    "std.string: find, contains, count, starts_with, ends_with, slice (characters, UTF-8)",
    r"""
import std.string

def main():
    s = "héllo wörld"
    print(std.string.find(s, "w"), std.string.find(s, "x"), std.string.find(s, ""))
    print(std.string.contains(s, "wö"), std.string.count("banana", "an"), std.string.count("aaa", ""))
    print(std.string.starts_with(s, "hé"), std.string.ends_with(s, "rld"), std.string.ends_with("a", "abc"))
    print(std.string.slice(s, 1, 4), std.string.slice(s, -5, -1), std.string.slice(s, 3, 100))
    print(std.string.slice(s, 5, 2) == "", len(std.string.slice(s, 0, 11)))
""",
)

prog(
    "string_transform",
    "std.string: split, join, replace, case, strip, repeat",
    r"""
from std.string import split, split_whitespace, join, replace, upper, lower, strip, lstrip, rstrip, repeat

def main():
    print(split("a,b,,c", ","), split("abc", ","), split("", ","), split("añb", ""))
    print(split_whitespace("  the quick\tbrown\n fox  "), split_whitespace("   "))
    parts = ["x", "y", "z"]
    print(join(parts, "-"), join(parts, ""), join([], ","), join(split("1 2 3", " "), "+"))
    print(replace("aXbXc", "X", "--"), replace("aaa", "a", "b"), replace("abc", "", "-"), replace("abc", "d", "e"))
    print(upper("Hello, Wörld!"), lower("ÀBC Def"))
    print("[" + strip("  pad  ") + "]", "[" + lstrip("  pad  ") + "]", "[" + rstrip("  pad  ") + "]")
    print(repeat("ab", 3), repeat("x", 0) == "")
""",
)

prog(
    "string_parse",
    "std.string: is_digit, is_alpha, to_int, to_float",
    r"""
from std.string import is_digit, is_alpha, to_int, to_float

def main():
    print(is_digit("0123"), is_digit("12a"), is_digit(""), is_alpha("abcXYZ"), is_alpha("ab1"))
    print(to_int("42"), to_int("-17"), to_int("+5"), to_int(""), to_int("-"), to_int("1.5"))
    print(to_int("9223372036854775807"), to_int("-9223372036854775808"), to_int("9223372036854775808"))
    print(to_float("3.25"), to_float("-0.5e-3"), to_float("1e10"), to_float(".5"), to_float("7."))
    print(to_float("1e"), to_float("abc"), to_float("0.1"), to_float("2.5E+2"))
    match to_int("123"):
        case Ok(v):
            print(v + 1)
        case Err(e):
            print(e)
""",
)

prog(
    "fmt",
    "std.fmt: fixed decimals, padding, hex and binary, thousands",
    r"""
import std.fmt

def main():
    print(std.fmt.fixed(3.14159, 2), std.fmt.fixed(2.675, 2), std.fmt.fixed(-0.001, 2), std.fmt.fixed(1.5, 0))
    print(std.fmt.fixed(1e20, 1), std.fmt.fixed(0.5, 0), std.fmt.fixed(2.5, 0), std.fmt.fixed(1.0, 5))
    print("[" + std.fmt.pad_left("ab", 5) + "]", "[" + std.fmt.pad_right("ab", 5) + "]", "[" + std.fmt.center("ab", 7) + "]")
    print("[" + std.fmt.pad_left("toolong", 3) + "]", std.fmt.zero_pad(7, 3), std.fmt.zero_pad(-7, 3), std.fmt.zero_pad(1234, 2))
    print(std.fmt.hex(255), std.fmt.hex(-255), std.fmt.hex(0), std.fmt.bin(10), std.fmt.bin(-3))
    print(std.fmt.thousands(1234567), std.fmt.thousands(-1000), std.fmt.thousands(999), std.fmt.thousands(0))
""",
)

prog(
    "random",
    "std.random: the PCG32 sequence for a seed, ranges, floats, shuffle",
    r"""
import std.random
import std.fmt

def main():
    r = std.random.rng(42)
    print(std.fmt.hex(r.next_u32()), std.fmt.hex(r.next_u32()), std.fmt.hex(r.next_u32()))
    a = std.random.rng(7)
    b = std.random.rng(7)
    same = True
    for i in range(1000):
        if a.next_u32() != b.next_u32():
            same = False
    print(same)
    counts = [0, 0, 0, 0, 0, 0]
    d = std.random.rng(1)
    for i in range(6000):
        counts[d.below(6)] += 1
    ok = True
    for c in counts:
        if c < 850 or c > 1150:
            ok = False
    print(ok, d.between(10, 10))
    u = std.random.rng(3)
    inside = True
    for i in range(1000):
        x = u.uniform()
        if x < 0.0 or x >= 1.0:
            inside = False
    print(inside)
    xs = [1, 2, 3, 4, 5, 6, 7, 8]
    std.random.rng(9).shuffle(xs)
    print(xs)
    xs.sort()
    print(xs)
""",
)

prog(
    "list_methods",
    "std.list: pop, insert, remove, index, contains, reverse, clear, extend, copy",
    r"""
def main():
    xs = [5, 3, 9, 1]
    last = xs.pop()
    print(last, xs)
    xs.insert(0, 7)
    xs.insert(-1, 8)
    xs.insert(100, 2)
    xs.insert(-100, 0)
    print(xs, xs.index(8), xs.index(42), xs.contains(3), xs.contains(4))
    print(xs.remove(3), xs.remove(3), xs)
    ys = xs.copy()
    ys.reverse()
    xs.extend(xs)
    print(xs, ys)
    names = ["ann", "bob"]
    names.extend(["cy"])
    names.insert(1, "al")
    gone = names.pop()
    print(names, gone, names.remove("al"), names)
    names.clear()
    print(names, len(names))
    empty: list[i64] = []
    empty.reverse()
    print(empty, empty.index(1))
""",
)

prog(
    "list_sort",
    "std.list: sort is stable and works for integers, floats and strings",
    r"""
def main():
    xs = [5, -3, 9, 1, 5, 0, -3]
    xs.sort()
    print(xs)
    fs = [2.5, -0.0, 1.0, 0.0, -1.5]
    fs.sort()
    print(fs)
    ss = ["pear", "Apple", "fig", "apple", "éclair", ""]
    ss.sort()
    print(ss)
    big: list[i64] = []
    for i in range(1000):
        big.append((i * 7919) % 1000)
    big.sort()
    ok = True
    for i in range(1000):
        if big[i] != i:
            ok = False
    print(ok)
    one = [1]
    one.sort()
    print(one)
""",
)

prog(
    "list_pop_empty",
    "std.list: pop on an empty list is a run-time error",
    r"""
def main():
    xs = [1]
    print(xs.pop())
    print(xs.pop())
""",
)

prog(
    "io",
    "std.io: reading lines from standard input, writing to standard error",
    r"""
# stdin: first line
# stdin: second  line
# stdin:
# stdin: last
import std.io

def main():
    first = std.io.read_line()
    print(first)
    rest = std.io.read_lines()
    print(rest, len(rest))
    print(std.io.read_line())
    std.io.eprint("to stderr")
""",
)

prog(
    "fs",
    "std.fs: write, append, read, lines, exists, remove, and the errors",
    r"""
import std.fs
import std.time

def main():
    path = "_fs_test_" + str(std.time.now_ns()) + ".txt"
    print(std.fs.exists(path))
    print(std.fs.write_text(path, "one\ntwo\n"))
    print(std.fs.append_text(path, "thrée"))
    print(std.fs.exists(path), std.fs.read_text(path))
    print(std.fs.read_lines(path))
    print(std.fs.remove(path), std.fs.exists(path))
    match std.fs.read_text("no/such/dir/file.txt"):
        case Ok(t):
            print("unexpected", t)
        case Err(e):
            print(e)
    match std.fs.remove(path):
        case Ok(b):
            print("unexpected", b)
        case Err(e):
            print("remove failed:", std.fs.exists(path))
""",
)

prog(
    "env",
    "std.env: arguments (none in tests) and environment variables",
    r"""
import std.env

def main():
    print(std.env.args(), len(std.env.args()))
    print(std.env.get("SCEPTER_SURELY_NOT_SET_42"))
    match std.env.get("PATH"):
        case Some(p):
            print(len(p) > 0)
        case _:
            print("no PATH")
""",
)

prog(
    "time",
    "std.time: the monotonic clock, sleeping, a stopwatch",
    r"""
import std.time

def main():
    a = std.time.now_ns()
    b = std.time.now_ns()
    print(b >= a, a > 0)
    w = std.time.stopwatch()
    std.time.sleep_ms(20)
    print(w.elapsed_ms() >= 15.0, w.elapsed_ns() >= 15000000)
    w.restart()
    print(w.elapsed_ms() < 1000.0)
""",
)


def float_text_program() -> str:
    """print, std.fmt.fixed and std.string.to_float on 400 seeded random doubles (all bit patterns,
    exact ties). printf and strtod are not correctly rounded on MinGW; the runtime's own exact
    conversions must agree with Python on every one."""
    import random
    import struct

    r = random.Random(2026)
    lines = ["import std.fmt", "import std.string", "", "def main():"]
    for i in range(400):
        x = struct.unpack("d", struct.pack("Q", r.getrandbits(64)))[0]
        if x != x or abs(x) == float("inf"):
            x = r.randrange(-1000, 1000) / 8.0
        if i % 4 == 0:
            x = r.randrange(-100000, 100000) / 8.0  # exact halves and quarters
        lines.append(f"    print({x!r}, std.fmt.fixed({x!r}, {r.randrange(0, 21)}))")
        lines.append(f'    print(std.string.to_float("{x!r}"))')
    return "\n".join(lines) + "\n"


prog(
    "float_text",
    "exact float printing, fixed formatting and parsing on 400 random doubles",
    float_text_program(),
)


if __name__ == "__main__":
    sys.exit(mc.main())
