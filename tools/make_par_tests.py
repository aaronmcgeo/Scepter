# ruff: noqa: E501  (the long lines are Scepter test programs inside strings)
"""Write tests/par/*.scep: `par for` programs (P3-M7) and programs the race checker must reject.

Expected output comes from the Python prototype, which runs `par for` one iteration after the other;
the compiled programs run it on the thread pool and must print the same (the race checker is what
makes that possible). Reuses tools/make_conformance.py.

Usage: python tools/make_par_tests.py
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_conformance as mc  # noqa: E402

mc.OUT = mc.ROOT / "tests" / "par"
mc.PROGRAMS.clear()
prog = mc.prog

prog(
    "squares",
    "par for writing out[i]: sums of squares, i32 and i64 ranges, two-argument range",
    r"""
def main():
    n = 20000
    out: list[i64] = []
    for i in range(n):
        out.append(0)
    par for i in range(n):
        out[i] = i * i
    total = 0
    for v in out:
        total += v
    print(total, out[0], out[n - 1])
    small: list[i32] = []
    for i in range(100):
        small.append(0)
    m: i32 = 100
    par for j in range(m):
        small[j] = j * 3
    print(small[99], len(small))
    par for k in range(10, 20):
        out[k] = -k
    print(out[9], out[10], out[19], out[20])
""",
)

prog(
    "shared_reads",
    "par for reading shared structs, strings and nested lists; new heap objects per iteration",
    r"""
struct Item:
    name: str
    weight: f64
    tags: list[str]

def describe(it: Item, k: i64) -> str:
    return it.name + "#" + str(k) + ":" + it.tags[k % len(it.tags)]

def main():
    items = [Item("ax", 1.5, ["a", "b"]), Item("by", 2.0, ["c"]), Item("cz", 0.25, ["d", "e", "f"])]
    n = 30000
    labels: list[str] = []
    weights: list[f64] = []
    for i in range(n):
        labels.append("")
        weights.append(0.0)
    par for i in range(n):
        it = items[i % 3]
        labels[i] = describe(it, i)
        weights[i] = it.weight * f64(i % 7)
    total = 0.0
    for w in weights:
        total += w
    print(labels[0], labels[1], labels[29999], total)
    print(len(labels), items[0].name, items[2].tags)
""",
)

prog(
    "matrix",
    "par for over rows: each iteration builds its own row (a new list) and stores it in out[i]",
    r"""
def make(n: i64, seed: i64) -> list[list[f64]]:
    m: list[list[f64]] = []
    for i in range(n):
        row: list[f64] = []
        for j in range(n):
            row.append(f64((i * 7 + j * 3 + seed) % 11) - 5.0)
        m.append(row)
    return m

def main():
    n = 60
    a = make(n, 1)
    b = make(n, 2)
    c: list[list[f64]] = []
    for i in range(n):
        c.append([])
    par for i in range(n):
        row: list[f64] = []
        for j in range(n):
            s = 0.0
            for k in range(n):
                s += a[i][k] * b[k][j]
            row.append(s)
        c[i] = row
    trace = 0.0
    for i in range(n):
        trace += c[i][i]
    print(trace, c[0][0], c[n - 1][n - 1], len(c), len(c[0]))
""",
)

prog(
    "calls_and_locals",
    "par for calling pure functions and methods; body-local structs and lists may change freely",
    r"""
struct Acc:
    total: i64
    seen: list[i64]

    def add(self, v: i64):
        self.total += v
        self.seen.append(v)

    def size(self) -> i64:
        return len(self.seen)

def collatz(n: i64) -> i64:
    steps = 0
    x = n
    while x != 1:
        if x % 2 == 0:
            x = x // 2
        else:
            x = 3 * x + 1
        steps += 1
    return steps

def main():
    n = 5000
    steps: list[i64] = []
    sizes: list[i64] = []
    for i in range(n):
        steps.append(0)
        sizes.append(0)
    par for i in range(1, n):
        acc = Acc(0, [])
        for j in range(10):
            if j == 7:
                break
            if j % 2 == 1:
                continue
            acc.add(j)
        steps[i] = collatz(i)
        sizes[i] = acc.size() + acc.total
    best = 0
    for i in range(n):
        if steps[i] > steps[best]:
            best = i
    print(best, steps[best], sizes[1], sizes[n - 1])
""",
)

prog(
    "dicts_sets",
    "par for reading a shared dict and set; each iteration builds a dict of its own",
    r"""
def main():
    ages: dict[str, i64] = dict()
    ages["ann"] = 31
    ages["bob"] = 42
    ages["cy"] = 27
    names = ["ann", "bob", "cy", "dee"]
    known: set[str] = set()
    known.add("bob")
    known.add("dee")
    n = 8000
    out: list[i64] = []
    for i in range(n):
        out.append(0)
    par for i in range(n):
        name = names[i % 4]
        own: dict[i64, i64] = dict()
        own[i] = i * 2
        v = ages.get_or(name, 0) + own[i]
        if known.contains(name):
            v += 1000
        out[i] = v
    total = 0
    for v in out:
        total += v
    print(total, out[0], out[1], out[3], len(ages), len(known))
""",
)

prog(
    "cycles",
    "par for whose iterations make reference cycles; the cycle collector frees them afterwards",
    r"""
struct Node:
    value: i64
    next: Option[Node]

def ring(k: i64) -> i64:
    a = Node(k, Nothing)
    b = Node(k + 1, Some(a))
    a.next = Some(b)
    return a.value + b.value

def main():
    n = 20000
    out: list[i64] = []
    for i in range(n):
        out.append(0)
    par for i in range(n):
        out[i] = ring(i)
    total = 0
    for v in out:
        total += v
    print(total, out[n - 1])
""",
)

prog(
    "edges",
    "empty and one-iteration par for, an inner par for (run on the same thread), par for over a list",
    r"""
def main():
    out: list[i64] = [0, 0, 0, 0, 0]
    par for i in range(0):
        out[i] = 1
    par for i in range(5, 3):
        out[i] = 2
    par for i in range(1):
        out[i] = 7
    grid: list[list[i64]] = [[0, 0], [0, 0], [0, 0]]
    par for i in range(3):
        row: list[i64] = [0, 0]
        par for j in range(2):
            row[j] = i * 10 + j
        grid[i] = row
    xs = [1, 2, 3]
    par for x in xs:
        y = x * 2
        z = y + 1
    print(out, grid)
""",
)

prog(
    "runtime_error",
    "a run-time error inside a par for body (only one iteration fails, so the report is the same)",
    r"""
def main():
    xs = [1, 2, 3]
    out: list[i64] = []
    for i in range(1000):
        out.append(0)
    par for i in range(1000):
        if i == 600:
            out[i] = xs[i]
        else:
            out[i] = i
    print(out[0])
""",
)

prog(
    "race_outer_variables",
    "the race checker: assigning to an outer variable or to the loop variable is E0415",
    r"""
def main():
    total = 0
    out: list[i64] = [0, 0, 0]
    par for i in range(3):
        total += i
        out[i] = i
        i = 2
    print(total, out)
""",
)

prog(
    "race_shared_data",
    "the race checker: writing items, fields and lists that other iterations can reach is E0415",
    r"""
struct P:
    x: i64

LIMITS: list[i64] = [1, 2]

def main():
    out: list[i64] = [0, 0, 0]
    grid: list[list[i64]] = [[1], [2], [3]]
    p = P(0)
    par for i in range(3):
        out[0] = i
        out[i + 1] = i
        p.x = i
        row = grid[i]
        row.append(4)
        grid[i][0] = 5
        LIMITS.append(i)
        tmp: list[i64] = []
        tmp.append(i)
""",
)

prog(
    "race_calls",
    "the race checker: calls of functions and methods that change their arguments, and output",
    r"""
struct Counter:
    n: i64

    def bump(self):
        self.n += 1

    def get(self) -> i64:
        return self.n

def fill(xs: list[i64]):
    xs.append(1)

def fill_twice(xs: list[i64]):
    fill(xs)

def show(x: i64):
    print(x)

def length(xs: list[i64]) -> i64:
    return len(xs)

def main():
    out: list[i64] = [0, 0]
    xs: list[i64] = [1]
    c = Counter(0)
    par for i in range(2):
        out[i] = length(xs) + len(out) + c.get()
        fill(out)
        fill_twice(out)
        c.bump()
        show(i)
        print(i)
        mine = Counter(i)
        mine.bump()
""",
)

prog(
    "race_return_break",
    "the race checker: return and break of the par for itself are E0416 (an inner loop's break is fine)",
    r"""
def first_even(xs: list[i64]) -> i64:
    par for i in range(len(xs)):
        for j in range(3):
            if j == 1:
                break
        if xs[i] % 2 == 0:
            return i
        if xs[i] < 0:
            break
    return -1

def main():
    print(first_even([1, 2]))
""",
)


prog(
    "race_reads",
    "the race checker: reading other items of a list the loop writes is E0415",
    r"""
def total(xs: list[i64]) -> i64:
    s = 0
    for x in xs:
        s += x
    return s

def main():
    out: list[i64] = [1, 2, 3, 4]
    other: list[i64] = [5, 6, 7, 8]
    par for i in range(1, 4):
        out[i] = out[i - 1] + 1
        out[i] += total(out)
        for x in out:
            y = x
        alias = out
        out[i] = out[i] * 2 + len(out) + other[i - 1] + total(other)
    print(out)
""",
)

prog(
    "same_list_twice",
    "two names for one list: the loop writes one and reads the other, so it runs in order",
    r"""
def prefix(a: list[i64], b: list[i64]):
    par for i in range(1, len(a)):
        b[i] = a[i - 1] + a[i]

def rows(g: list[list[i64]], h: list[list[i64]]):
    par for i in range(1, len(g)):
        h[i] = [g[i - 1][0] + 1, i]

def main():
    n = 5000
    a: list[i64] = []
    b: list[i64] = []
    g: list[list[i64]] = []
    h: list[list[i64]] = []
    for i in range(n):
        a.append(i)
        b.append(0)
        g.append([i, 0])
        h.append([])
    prefix(a, b)
    print(b[1], b[4999])
    prefix(a, a)
    print(a[1], a[2], a[4999])
    rows(g, h)
    print(h[1], h[4999])
    rows(g, g)
    print(g[1], g[4999])
""",
)


if __name__ == "__main__":
    sys.exit(mc.main())
