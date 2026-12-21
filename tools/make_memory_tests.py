"""Write tests/memory/*.sct: programs that build, share, mutate and drop heap values.

Every program runs under the debug leak tracker (a leak exits with code 71), so a passing test
proves both the output and that every object was freed. Expected output comes from the Python
prototype, exactly like tools/make_conformance.py (whose helpers this script reuses).

Usage: python tools/make_memory_tests.py
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import make_conformance as mc  # noqa: E402

mc.OUT = mc.ROOT / "tests" / "memory"
mc.PROGRAMS.clear()
prog = mc.prog

prog(
    "string_building",
    "strings built in a loop, overwritten and concatenated",
    r"""
def main():
    s = ""
    for i in range(20):
        s = s + str(i) + ","
    print(s, len(s))
    t = s
    s = "reset"
    print(t == s, len(t), s)
    parts: list[str] = []
    for i in range(5):
        parts.append("p" + str(i))
    joined = ""
    for p in parts:
        joined += p
    print(joined)
""",
)

prog(
    "shared_structs",
    "a struct referenced from several places, then let go piece by piece",
    r"""
struct Item:
    name: str
    qty: i64

struct Bag:
    items: list[Item]
    owner: str

def main():
    a = Item("apple", 3)
    b = Item("pear", 1)
    bag = Bag([a, b, a], "ann")
    other = Bag([b], bag.owner + "-copy")
    a.qty = 10
    print(bag.items[0].qty, bag.items[2].qty, other.owner)
    bag.items = []
    print(len(bag.items), a.name, other.items[0].name)
    other.items[0].name = "plum"
    print(b.name)
""",
)

prog(
    "overwrite_in_loops",
    "heap locals overwritten many times, with early exits",
    r"""
struct P:
    x: i64

def find(xs: list[P], want: i64) -> Option[P]:
    for p in xs:
        if p.x == want:
            return Some(p)
    return Nothing

def main():
    xs: list[P] = []
    for i in range(100):
        xs.append(P(i))
    cur = P(-1)
    for i in range(50):
        cur = xs[i]
        if i == 40:
            break
    print(cur.x)
    for w in [5, 500]:
        match find(xs, w):
            case Some(p):
                print("found", p.x)
            case _:
                print("missing", w)
    i = 0
    while True:
        tmp = [i, i + 1]
        i += 1
        if i > 10:
            print(tmp)
            break
""",
)

prog(
    "return_values",
    "heap values returned through several calls, kept or thrown away",
    r"""
struct Pair:
    a: str
    b: list[i64]

def make(n: i64) -> Pair:
    return Pair("n" + str(n), [n, n * 2])

def pass_through(p: Pair) -> Pair:
    return p

def first_list(p: Pair) -> list[i64]:
    return p.b

def label(n: i64) -> str:
    if n > 0:
        return "pos"
    return "non-pos"

def main():
    p = pass_through(make(3))
    print(p.a, p.b)
    make(4)
    label(1)
    xs = first_list(make(5))
    xs.append(99)
    print(xs, label(-1), label(1))
    print(pass_through(pass_through(p)).b)
""",
)

prog(
    "nested_lists",
    "lists of lists of strings: copies, aliasing and replacement",
    r"""
def grid(n: i64) -> list[list[str]]:
    rows: list[list[str]] = []
    for i in range(n):
        row: list[str] = []
        for j in range(n):
            row.append(str(i * n + j))
        rows.append(row)
    return rows

def main():
    g = grid(3)
    alias = g[1]
    g[1] = ["x"]
    print(alias, g)
    g[0][0] = "zero"
    h = g
    h.append(alias)
    print(len(g), g[3])
    for r in g:
        r.append("!")
    print(g)
""",
)

prog(
    "options_results",
    "Option and Result carrying heap payloads",
    r"""
struct Rec:
    id: i64
    tags: list[str]

def lookup(xs: list[Rec], id: i64) -> Option[Rec]:
    for r in xs:
        if r.id == id:
            return Some(r)
    return Nothing

def parse(s: str) -> Result[i64, str]:
    if s == "one":
        return Ok(1)
    return Err("bad input: " + s)

def main():
    xs = [Rec(1, ["a"]), Rec(2, ["b", "c"])]
    o = lookup(xs, 2)
    match o:
        case Some(r):
            r.tags.append("d")
            print(r.tags)
        case _:
            print("none")
    o = lookup(xs, 9)
    print(o)
    for s in ["one", "two"]:
        match parse(s):
            case Ok(v):
                print("ok", v)
            case Err(e):
                print(e)
    nested: Option[Option[str]] = Some(Some("deep"))
    print(nested)
""",
)

prog(
    "enum_trees",
    "recursive enum trees built, shared and discarded",
    r"""
enum Tree:
    Leaf(str)
    Node(Tree, Tree)

def build(d: i64) -> Tree:
    if d == 0:
        return Tree.Leaf("x" + str(d))
    return Tree.Node(build(d - 1), build(d - 1))

def count(t: Tree) -> i64:
    match t:
        case Leaf(s):
            return len(s)
        case Node(a, b):
            return count(a) + count(b)

def main():
    total = 0
    for i in range(30):
        t = build(6)
        total += count(t)
    print(total)
    small = build(1)
    both = Tree.Node(small, small)
    print(both)
""",
)

prog(
    "methods_mutating",
    "methods that replace heap fields of self",
    r"""
struct Log:
    lines: list[str]
    last: str

    def add(self, s: str):
        self.lines.append(s)
        self.last = s

    def clear(self):
        self.lines = []
        self.last = ""

    def summary(self) -> str:
        return str(len(self.lines)) + ":" + self.last

def main():
    log = Log([], "")
    for i in range(10):
        log.add("line " + str(i))
    print(log.summary())
    keep = log.lines
    log.clear()
    print(log.summary(), len(keep))
    log.add("again")
    print(log.summary(), keep[9])
""",
)

prog(
    "constants_heap",
    "module constants holding strings and lists",
    r"""
NAME: str = "scepter"
WORDS: list[str] = ["atom", "economy"]
GREETING: str = NAME + "!"

def main():
    w = WORDS
    w.append("rc")
    print(WORDS, GREETING, len(NAME))
    s = GREETING
    s += "?"
    print(s, GREETING)
""",
)

prog(
    "many_short_lived",
    "many small objects made and freed (exercises the allocator's free lists)",
    r"""
struct V:
    x: f64
    y: f64

    def add(self, o: V) -> V:
        return V(self.x + o.x, self.y + o.y)

def main():
    acc = V(0.0, 0.0)
    for i in range(200000):
        acc = acc.add(V(1.0, 0.5))
    print(acc.x, acc.y)
    total = 0
    for i in range(20000):
        xs = [i, i, i]
        total += len(xs)
    print(total)
""",
)

prog(
    "deep_recursion",
    "deep recursion passing and returning heap values",
    r"""
def build(n: i64, acc: list[i64]) -> list[i64]:
    if n == 0:
        return acc
    acc.append(n)
    return build(n - 1, acc)

def depth_str(n: i64) -> str:
    if n == 0:
        return ""
    return depth_str(n - 1) + "."

def main():
    xs = build(2000, [])
    print(len(xs), xs[0], xs[1999])
    print(len(depth_str(2000)))
""",
)

prog(
    "huge_list",
    "a list of one million integers, copied and dropped",
    r"""
def main():
    xs: list[i64] = []
    for i in range(1000000):
        xs.append(i)
    ys = xs
    total = 0
    for v in ys:
        total += v
    print(len(xs), total)
    xs = []
    print(len(xs), len(ys))
""",
)

prog(
    "runtime_error_exit",
    "a run-time error ends the program without a leak report",
    r"""
def main():
    xs = ["a", "b"]
    s = xs[0] + "c"
    print(s)
    print(xs[5])
""",
)


if __name__ == "__main__":
    sys.exit(mc.main())
