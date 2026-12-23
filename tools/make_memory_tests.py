"""Write tests/memory/*.scep: programs that build, share, mutate and drop heap values.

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


# ---- cycles (P3-M4): reference counting alone would leak every one of these ----

CYCLE_NODE = """struct N:
    v: i64
    name: str
    next: Option[N]
    prev: Option[N]
"""

prog(
    "cycle_two_nodes",
    "two objects that point at each other are freed",
    CYCLE_NODE
    + r"""
def main():
    a = N(1, "a", Nothing, Nothing)
    b = N(2, "b", Some(a), Nothing)
    a.next = Some(b)
    match a.next:
        case Some(x):
            print(x.name, x.v)
        case _:
            print("none")
""",
)

prog(
    "cycle_self",
    "an object that points at itself is freed",
    CYCLE_NODE
    + r"""
def main():
    a = N(7, "self", Nothing, Nothing)
    a.next = Some(a)
    a.prev = Some(a)
    match a.next:
        case Some(x):
            print(x.v)
        case _:
            print("none")
""",
)

prog(
    "cycle_doubly_linked",
    "a doubly linked list of 1000 nodes, walked both ways, then dropped",
    CYCLE_NODE
    + r"""
def main():
    head = N(0, "n0", Nothing, Nothing)
    tail = head
    for i in range(1, 1000):
        n = N(i, "n" + str(i), Nothing, Some(tail))
        tail.next = Some(n)
        tail = n
    total = 0
    cur: Option[N] = Some(head)
    going = True
    while going:
        match cur:
            case Some(x):
                total += x.v
                cur = x.next
            case _:
                going = False
    back = 0
    cur = Some(tail)
    going = True
    while going:
        match cur:
            case Some(x):
                back += 1
                cur = x.prev
            case _:
                going = False
    print(total, back)
""",
)

prog(
    "cycle_many_in_loop",
    "30000 small garbage cycles, so the collector runs while the program runs",
    CYCLE_NODE
    + r"""
def ring(k: i64) -> i64:
    a = N(k, "x" + str(k), Nothing, Nothing)
    b = N(k + 1, "y", Some(a), Nothing)
    c = N(k + 2, "z", Some(b), Nothing)
    a.next = Some(c)
    return a.v + b.v + c.v

def main():
    total = 0
    for i in range(30000):
        total += ring(i)
    print(total)
""",
)

prog(
    "cycle_live_survives",
    "a cycle still in use is kept, with the right counts, while garbage cycles around it go",
    CYCLE_NODE
    + r"""
def junk(k: i64):
    a = N(k, "junk", Nothing, Nothing)
    a.next = Some(a)

def main():
    a = N(1, "keep-a", Nothing, Nothing)
    b = N(2, "keep-b", Some(a), Nothing)
    a.next = Some(b)
    for i in range(25000):
        junk(i)
    match a.next:
        case Some(x):
            x.name = x.name + "!"
            print(x.name, x.v)
        case _:
            print("lost")
    match b.next:
        case Some(y):
            print(y.name)
        case _:
            print("lost")
""",
)

prog(
    "cycle_graph_lists",
    "a graph whose nodes keep lists of neighbours, with back edges",
    r"""
struct G:
    id: i64
    out: list[G]

def main():
    nodes: list[G] = []
    for i in range(50):
        nodes.append(G(i, []))
    for i in range(50):
        nodes[i].out.append(nodes[(i + 1) % 50])
        nodes[i].out.append(nodes[(i * 7) % 50])
    edges = 0
    for n in nodes:
        edges += len(n.out)
    print(edges, nodes[49].out[0].id, nodes[3].out[1].id)
    nodes = []
    print(len(nodes))
""",
)

prog(
    "cycle_through_enum",
    "a cycle that passes through an enum payload",
    r"""
enum Link:
    To(Holder)
    Nowhere

struct Holder:
    label: str
    link: Link

def main():
    a = Holder("a", Link.Nowhere)
    b = Holder("b", Link.To(a))
    a.link = Link.To(b)
    match a.link:
        case To(h):
            print(h.label)
        case Nowhere:
            print("nowhere")
""",
)

prog(
    "cycle_points_to_live",
    "a garbage cycle that refers to a live object leaves that object alive",
    CYCLE_NODE
    + r"""
def main():
    keep = N(100, "keep", Nothing, Nothing)
    for i in range(20000):
        a = N(i, "a", Some(keep), Nothing)
        b = N(i, "b", Some(a), Some(keep))
        a.prev = Some(b)
    keep.name = keep.name + "-ok"
    print(keep.name, keep.v)
""",
)

prog(
    "cycle_long_ring",
    "a ring of 100000 nodes (the collector walks it without recursion)",
    CYCLE_NODE
    + r"""
def main():
    head = N(0, "h", Nothing, Nothing)
    cur = head
    for i in range(1, 100000):
        n = N(i, "", Nothing, Nothing)
        cur.next = Some(n)
        cur = n
    cur.next = Some(head)
    print(cur.v)
""",
)


if __name__ == "__main__":
    sys.exit(mc.main())
