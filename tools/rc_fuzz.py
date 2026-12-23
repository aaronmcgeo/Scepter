"""RC fuzzing: random programs that build, share, mutate and drop strings, lists, structs and enums.

Each program is generated from a seed, run on the Python prototype (the reference) and compiled
natively with the debug leak tracker. A program passes when the outputs are identical and the native
run exits 0 (a leak exits 71). `Nd` objects are linked at random, so the programs also make
cycles, which only the cycle collector (P3-M4) can free.

Usage: python tools/rc_fuzz.py [--count 300] [--seed 0] [-j 6] [--keep DIR] [--release]
"""

from __future__ import annotations

import argparse
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")

HEADER = """struct Box:
    name: str
    data: list[i64]

    def tag(self, s: str):
        self.name = self.name + s

enum Tree:
    Leaf(str)
    Node(Tree, Tree)

def keep_or_new(b: Box, n: i64) -> Box:
    if n % 2 == 0:
        return b
    return Box(b.name + "'", [n])

def grow(xs: list[i64], n: i64) -> list[i64]:
    xs.append(n)
    if n > 50:
        return [n]
    return xs

def first_box(bs: list[Box]) -> Option[Box]:
    for b in bs:
        return Some(b)
    return Nothing

def size(t: Tree) -> i64:
    match t:
        case Leaf(s):
            return len(s)
        case Node(a, b):
            return size(a) + size(b)

struct Nd:
    v: i64
    nx: Option[Nd]
    kids: list[Nd]

def nd_sum(n: Nd) -> i64:
    total = n.v
    for k in n.kids:
        total += k.v
    return total

def main():
"""

ND = ["n0", "n1", "n2"]
S, L, B, BL, OPT, T = (
    [f"s{i}" for i in range(3)],
    [f"l{i}" for i in range(3)],
    [f"b{i}" for i in range(3)],
    [f"bl{i}" for i in range(2)],
    ["o0", "o1"],
    ["t0", "t1"],
)


class Gen:
    def __init__(self, seed: int) -> None:
        self.r = random.Random(seed)
        self.lines: list[str] = []

    def emit(self, depth: int, text: str) -> None:
        self.lines.append("    " * depth + text)

    def pick(self, xs: list[str]) -> str:
        return self.r.choice(xs)

    def num(self) -> int:
        return self.r.randint(0, 99)

    def stmt(self, depth: int) -> None:
        r, c, n = self.r, self.pick, self.num
        k = r.randrange(41)
        if k == 0:
            self.emit(depth, f'{c(S)} = {c(S)} + "{chr(97 + n() % 26)}"')
        elif k == 1:
            self.emit(depth, f"{c(S)} = str({n()}) + {c(S)}")
        elif k == 2:
            self.emit(depth, f"{c(S)} = {c(B)}.name")
        elif k == 3:
            self.emit(depth, f"{c(L)} = {c(L)}")
        elif k == 4:
            self.emit(depth, f"{c(L)} = [{n()}, {n()}]")
        elif k == 5:
            self.emit(depth, f"{c(L)}.append({n()})")
        elif k == 6:
            v = c(L)
            self.emit(depth, f"if len({v}) > 0:")
            self.emit(depth + 1, f"{v}[0] = {n()}")
        elif k == 7:
            self.emit(depth, f"{c(B)} = Box({c(S)}, {c(L)})")
        elif k == 8:
            self.emit(depth, f"{c(B)}.name = {c(S)}")
        elif k == 9:
            self.emit(depth, f"{c(B)}.data = {c(L)}")
        elif k == 10:
            self.emit(depth, f"{c(L)} = {c(B)}.data")
        elif k == 11:
            self.emit(depth, f"{c(BL)}.append({c(B)})")
        elif k == 12:
            v = c(BL)
            self.emit(depth, f"if len({v}) > 0:")
            self.emit(depth + 1, f"{c(B)} = {v}[len({v}) - 1]")
        elif k == 13:
            self.emit(depth, f"{c(BL)} = {c(BL)}")
        elif k == 14:
            self.emit(depth, f"{c(BL)} = [{c(B)}, {c(B)}]")
        elif k == 15:
            self.emit(depth, f"{c(B)} = keep_or_new({c(B)}, {n()})")
        elif k == 16:
            self.emit(depth, f"{c(L)} = grow({c(L)}, {n()})")
        elif k == 17:
            self.emit(depth, f"{c(OPT)} = first_box({c(BL)})")
        elif k == 18:
            self.emit(depth, f"{c(OPT)} = Some({c(B)})")
        elif k == 19:
            self.emit(depth, f"match {c(OPT)}:")
            self.emit(depth + 1, "case Some(x):")
            self.emit(depth + 2, f"{c(B)} = x")
            self.emit(depth + 1, "case _:")
            self.emit(depth + 2, f"{c(OPT)} = Nothing")
        elif k == 20:
            self.emit(depth, f"{c(T)} = Tree.Node({c(T)}, Tree.Leaf({c(S)}))")
        elif k == 21:
            self.emit(depth, f"{c(B)}.tag({c(S)})")
        elif k == 24:
            # a struct that never leaves the function (escape analysis puts it on the stack)
            self.emit(depth, f"tmp = Box({c(S)}, {c(L)})")
            self.emit(depth, f"tmp.tag({c(S)})")
            self.emit(depth, "print(tmp.name, len(tmp.data))")
        elif k == 25:
            self.emit(depth, f"print(Box({c(S)} + {c(S)}, [{n()}]).name)")
        elif k == 26:
            # a borrowed read that is then kept
            self.emit(depth, f"tmp2 = Box({c(S)}, {c(L)})")
            self.emit(depth, f"{c(S)} = tmp2.name")
            self.emit(depth, f"{c(L)} = tmp2.data")
        elif k == 27:
            self.emit(depth, f"{c(ND)}.nx = Some({c(ND)})")
        elif k == 28:
            self.emit(depth, f"{c(ND)}.kids.append({c(ND)})")
        elif k == 29:
            self.emit(depth, f"{c(ND)} = Nd({n()}, Nothing, [])")
        elif k == 30:
            self.emit(depth, f"{c(ND)} = {c(ND)}")
        elif k == 31:
            self.emit(depth, f"match {c(ND)}.nx:")
            self.emit(depth + 1, "case Some(x):")
            self.emit(depth + 2, f"{c(ND)} = x")
            self.emit(depth + 1, "case _:")
            self.emit(depth + 2, f"{c(ND)}.kids = []")
        elif k == 32:
            self.emit(depth, f"print(nd_sum({c(ND)}), len({c(ND)}.kids))")
        elif k == 33:
            self.emit(depth, f"dm[{c(S)}] = {c(B)}")
        elif k == 34:
            key = c(S)
            self.emit(depth, f"if dm.contains({key}):")
            self.emit(depth + 1, f"{c(B)} = dm[{key}]")
        elif k == 35:
            self.emit(depth, f"dm.remove({c(S)})")
        elif k == 36:
            self.emit(depth, f"dl[{r.randint(0, 5)}] = {c(L)}")
        elif k == 37:
            self.emit(depth, f"{c(L)} = dl.get_or({r.randint(0, 5)}, {c(L)})")
        elif k == 38:
            self.emit(depth, f"st.add({c(S)})")
            self.emit(depth, f"st.remove({c(S)})")
        elif k == 39:
            self.emit(depth, "for dk in dm:")
            self.emit(depth + 1, f"dm[dk].tag({c(S)})")
        elif k == 40:
            self.emit(depth, "print(len(dm), dm.keys(), len(dl), st)")
            self.emit(depth, f"match dm.get({c(S)}):")
            self.emit(depth + 1, "case Some(x):")
            self.emit(depth + 2, "print(x.name)")
            self.emit(depth + 1, "case _:")
            self.emit(depth + 2, "print(dl.values())")
        elif k == 22 and depth < 3:
            self.emit(depth, f"for i{depth} in range({r.randint(1, 3)}):")
            for _ in range(r.randint(1, 3)):
                self.stmt(depth + 1)
        elif k == 23 and depth < 3:
            self.emit(depth, f"if len({c(L)}) > {r.randint(0, 4)}:")
            for _ in range(r.randint(1, 2)):
                self.stmt(depth + 1)
            self.emit(depth, "else:")
            self.stmt(depth + 1)
        else:
            self.print(depth)

    def print(self, depth: int) -> None:
        r, c = self.r, self.pick
        k = r.randrange(5)
        if k == 0:
            self.emit(depth, f"print({c(S)}, len({c(S)}))")
        elif k == 1:
            self.emit(depth, f"print({c(L)})")
        elif k == 2:
            self.emit(depth, f"print({c(B)}.name, {c(B)}.data)")
        elif k == 3:
            self.emit(depth, f"print(len({c(BL)}), {c(OPT)}, size({c(T)}))")
        else:
            self.emit(depth, f"print({c(T)})")

    def program(self) -> str:
        r = self.r
        d = 1
        for i, s in enumerate(S):
            self.emit(d, f'{s} = "s{i}"')
        for i, v in enumerate(L):
            self.emit(d, f"{v}: list[i64] = [{i}]")
        for i, b in enumerate(B):
            self.emit(d, f'{b} = Box("b{i}", {L[i]})')
        for v in BL:
            self.emit(d, f"{v}: list[Box] = [{B[0]}]")
        for v in OPT:
            self.emit(d, f"{v}: Option[Box] = Nothing")
        for i, t in enumerate(T):
            self.emit(d, f'{t} = Tree.Leaf("t{i}")')
        for i, v in enumerate(ND):
            self.emit(d, f"{v} = Nd({i}, Nothing, [])")
        self.emit(d, "dm: dict[str, Box] = dict()")
        self.emit(d, "dl: dict[i64, list[i64]] = dict()")
        self.emit(d, "st: set[str] = set()")
        for _ in range(r.randint(10, 30)):
            self.stmt(d)
        for s in S:
            self.emit(d, f"print({s})")
        for v in L:
            self.emit(d, f"print({v})")
        for b in B:
            self.emit(d, f"print({b}.name, {b}.data)")
        for t in T:
            self.emit(d, f"print(size({t}))")
        for v in ND:
            self.emit(d, f"print(nd_sum({v}), len({v}.kids))")
        self.emit(d, "print(len(dm), dl, st)")
        return HEADER + "\n".join(self.lines) + "\n"


def run(cmd: list[str]) -> tuple[int, str, str]:
    env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
    p = subprocess.run(
        cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", env=env, timeout=120
    )
    return p.returncode, p.stdout.replace("\r\n", "\n"), p.stderr.replace("\r\n", "\n")


def check(seed: int, workdir: Path, release: bool) -> str | None:
    """None when the program passes, otherwise a one-line reason."""
    path = workdir / f"fuzz_{seed}.scep"
    path.write_text(Gen(seed).program(), encoding="utf-8", newline="\n")
    pc, pout, perr = run([sys.executable, "-m", "scepter_proto", "run", str(path)])
    if pc != 0:
        return f"seed {seed}: the prototype exited {pc}: {perr.strip().splitlines()[:1]}"
    native = [str(EXE), "run", str(path)] + (["--release"] if release else [])
    nc, nout, nerr = run(native)
    if nc != 0:
        return f"seed {seed}: native exited {nc}: {' | '.join(nerr.strip().splitlines()[:4])}"
    if nout != pout:
        return f"seed {seed}: outputs differ"
    path.unlink()
    return None


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--count", type=int, default=300)
    ap.add_argument("--seed", type=int, default=0, help="first seed")
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--keep", type=Path, help="write the programs here (failures are kept)")
    ap.add_argument("--release", action="store_true")
    args = ap.parse_args()
    if not EXE.exists():
        print(f"rc_fuzz: {EXE} not found (run cargo build first)", file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory() as tmp:
        workdir = args.keep or Path(tmp)
        workdir.mkdir(parents=True, exist_ok=True)
        seeds = range(args.seed, args.seed + args.count)
        with ThreadPoolExecutor(args.jobs) as pool:
            results = list(pool.map(lambda s: check(s, workdir, args.release), seeds))
    failures = [r for r in results if r]
    for f in failures:
        print(f)
    print(f"rc_fuzz: {args.count - len(failures)}/{args.count} programs leak-free and identical")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
