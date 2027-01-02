"""What a call from Python and small objects in a module cost: an old version against today.

    python bench/phase6_5/calls.py [--rounds 40] [--base v0.6.1]

A module for Python remembers what a call makes, so that it can be freed after an error. This says
what that costs when nothing goes wrong. The old version is there twice, which shows the noise.
"""

from __future__ import annotations

import argparse
import random
import statistics as st
import subprocess
import sys
import tempfile
import timeit
from collections.abc import Callable
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / d) for d in ("bench", "bench/phase4")]
from ab import EXE, alone, on_mains, stay_awake  # noqa: E402
from compare import compiler_of  # noqa: E402

MODULE = """
@export
def nothing():
    pass


@export
def add(a: i64, b: i64) -> i64:
    return a + b


@export
def shout(s: str) -> str:
    return s + "!"


@export
def halves(xs: list[f64]) -> list[f64]:
    out: list[f64] = []
    for x in xs:
        out.append(x / 2.0)
    return out


struct Chain:
    value: i64
    next: Option[Chain]


## Makes and frees n small objects.
@export
def objects(n: i64) -> i64:
    t = 0
    for i in range(n):
        a = Chain(i, Some(Chain(i, Nothing)))
        match a.next:
            case Some(b):
                t += b.value
            case Nothing:
                pass
    return t


## Makes n texts and keeps them until the end.
@export
def texts(n: i64) -> i64:
    all: list[str] = []
    for i in range(n):
        all.append("number " + str(i))
    return len(all)
"""
# What is called, with which arguments, how often for one measurement, and how much is in one call
CALLS: dict[str, tuple[str, tuple[object, ...], int, int]] = {
    "a function that does nothing": ("nothing", (), 200_000, 1),
    "adding two numbers": ("add", (1, 2), 200_000, 1),
    "a text in and out": ("shout", ("hello",), 100_000, 1),
    "a list of 10 in and out": ("halves", ([1.0] * 10,), 50_000, 1),
    "making and freeing an object": ("objects", (100_000,), 1, 200_000),
    "making a text": ("texts", (50_000,), 1, 50_000),
}


def interval(ratios: list[float]) -> tuple[float, float]:
    draw = random.Random(1)
    medians = sorted(st.median(draw.choices(ratios, k=len(ratios))) for _ in range(4000))
    return medians[100], medians[3899]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=40)
    ap.add_argument("--base", default="v0.6.1")
    args = ap.parse_args()
    stay_awake()
    subprocess.run(["cargo", "build", "-q", "-p", "scepter-driver"], cwd=ROOT, check=True)
    folder = Path(tempfile.mkdtemp(prefix="scepter-calls-"))
    old = compiler_of(args.base)
    for name, exe, home in (("calls_old", old, old.parents[2]), ("calls_now", EXE, ROOT)):
        source = folder / f"{name}.scep"
        source.write_text(MODULE, encoding="utf-8")
        cmd = [str(exe), "build", "--python-module", name, str(source), "-o", str(folder)]
        subprocess.run(cmd, cwd=home, check=True, stdout=subprocess.DEVNULL)
    sys.path.insert(0, str(folder))
    import calls_now
    import calls_old

    lock = alone()
    who = {args.base: calls_old, "now": calls_now, f"{args.base} again": calls_old}
    print(f"| | {args.base} | now | Time, now / {args.base} | {args.base} against itself |")
    print("| --- | --- | --- | --- | --- |")
    for what, (function, values, times, inside) in CALLS.items():
        got: dict[str, list[float]] = {name: [] for name in who}
        run: dict[str, Callable[[], float]] = {}
        for name, module in who.items():
            f = partial(getattr(module, function), *values)
            run[name] = partial(timeit.Timer(f).timeit, times)
        for turn in range(args.rounds + 1):
            for name in random.sample(list(who), len(who)):
                seconds = on_mains(run[name])
                if turn > 0:  # the first one warms up
                    got[name].append(seconds / times / inside * 1e9)
        cells = []
        for name in ("now", f"{args.base} again"):
            ratios = [a / b for a, b in zip(got[name], got[args.base], strict=True)]
            low, high = interval(ratios)
            cells.append(f"{st.median(ratios):.3f} ({low:.3f} to {high:.3f})")
        times_ns = [f"{st.median(got[name]):.0f} ns" for name in (args.base, "now")]
        print(f"| {what} | {' | '.join([*times_ns, *cells])} |", flush=True)
    lock.close()


if __name__ == "__main__":
    main()
