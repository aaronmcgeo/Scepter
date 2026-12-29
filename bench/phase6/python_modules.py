"""Scepter called from Python, against Python and NumPy.

    python bench/phase6/python_modules.py [--runs 15] [--out python-modules.md]

Builds fastmath.scep, checks that all of them give the same results, and then lets them take turns.
Leave the computer alone while it runs, on mains power.
"""

from __future__ import annotations

import argparse
import math
import platform
import statistics
import subprocess
import sys
import tempfile
import time
import timeit
from collections.abc import Callable
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
EXE = ROOT / "target" / "release" / ("scepter.exe" if sys.platform == "win32" else "scepter")
WIDTH, HEIGHT, LIMIT = 300, 200, 100
ROWS, COLUMNS = 300, 8


# ---- the same in Python ----


def mandelbrot(width: int, height: int, limit: int) -> list[int]:
    out = []
    for py in range(height):
        for px in range(width):
            cx = px / width * 3.0 - 2.0
            cy = py / height * 2.0 - 1.0
            x = y = 0.0
            n = 0
            while n < limit and x * x + y * y <= 4.0:
                x, y = x * x - y * y + cx, 2.0 * x * y + cy
                n += 1
            out.append(n)
    return out


def distances(x: list[list[float]]) -> list[list[float]]:
    out = []
    for a in x:
        row = []
        for b in x:
            d = 0.0
            for p, q in zip(a, b, strict=True):
                t = p - q
                d += t * t
            row.append(math.sqrt(d))
        out.append(row)
    return out


# ---- and in NumPy ----


def mandelbrot_np(width: int, height: int, limit: int) -> np.ndarray:
    cx = np.arange(width) / width * 3.0 - 2.0
    cy = np.arange(height)[:, None] / height * 2.0 - 1.0
    c = (cx + 1j * cy).ravel()
    z = np.zeros_like(c)
    steps = np.zeros(c.size, dtype=np.int64)
    inside = np.arange(c.size)
    for _ in range(limit):
        steps[inside] += 1
        z = z * z + c
        stay = z.real * z.real + z.imag * z.imag <= 4.0
        z, c, inside = z[stay], c[stay], inside[stay]
    return steps


def distances_np(x: np.ndarray) -> np.ndarray:
    s = (x * x).sum(1)[:, None]
    return np.sqrt(np.maximum(s + s.T - 2.0 * (x @ x.T), 0.0))


# ---- measuring ----


def once(f: Callable[[], object]) -> float:
    start = time.perf_counter()
    f()
    return time.perf_counter() - start


def race(ways: dict[str, Callable[[], object]], runs: int) -> dict[str, list[float]]:
    """They take turns, after one round for warming up. What takes seconds runs 5 times."""
    slow = {name: once(f) > 0.5 for name, f in ways.items()}
    times: dict[str, list[float]] = {name: [] for name in ways}
    for i in range(runs):
        for name, f in ways.items():
            if i < 5 or not slow[name]:
                times[name].append(once(f))
    return times


def shown(seconds: float) -> str:
    return f"{seconds * 1e3:.1f} ms" if seconds < 1 else f"{seconds:.2f} s"


def table(title: str, times: dict[str, list[float]]) -> list[str]:
    base = statistics.median(next(iter(times.values())))
    lines = [
        f"## {title}",
        "",
        "| | median | min to max | against Python |",
        "| --- | --- | --- | --- |",
    ]
    for name, t in times.items():
        m = statistics.median(t)
        speed = base / m
        lines.append(
            f"| {name} | {shown(m)} | {shown(min(t))} to {shown(max(t))} | {speed:.3g} times |"
        )
    return [*lines, ""]


def per_call(ways: dict[str, str], names: dict[str, object], runs: int) -> list[str]:
    """What one call costs: a loop with it, less the same loop with nothing in it."""
    n = 100_000

    def timed(what: str) -> float:
        return statistics.median(timeit.Timer(what, globals=names).repeat(runs, n)) / n

    lines = ["## One call", "", "| | median |", "| --- | --- |"]
    empty = timed("pass")
    for name, what in ways.items():
        lines.append(f"| {name} | {(timed(what) - empty) * 1e9:.0f} ns |")
    return [*lines, ""]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=15)
    ap.add_argument("--out", type=Path)
    args = ap.parse_args()
    folder = tempfile.mkdtemp(prefix="scepter bench ")
    source = str(HERE / "fastmath.scep")
    subprocess.run(
        [str(EXE), "build", "--python-module", "fastmath", source, "-o", folder], check=True
    )
    sys.path.insert(0, folder)
    import fastmath

    m = (WIDTH, HEIGHT, LIMIT)
    want = mandelbrot(*m)
    assert fastmath.mandelbrot(*m) == want == fastmath.mandelbrot_1(*m)
    # A point on the edge may come out differently: complex numbers are multiplied in another order.
    off = int((np.abs(mandelbrot_np(*m) - np.array(want)) > 1).sum())
    assert off < 50, off

    x = np.random.default_rng(1).random((ROWS, COLUMNS))
    x32, rows = x.astype("float32"), x.tolist()
    d = np.array(distances(rows))
    assert np.array_equal(d, fastmath.distances(rows))
    assert np.allclose(d, distances_np(x32), atol=2e-3)
    assert np.allclose(d, fastmath.distances_of(x32), atol=2e-3)

    pictures = race(
        {
            "Python": lambda: mandelbrot(*m),
            "NumPy": lambda: mandelbrot_np(*m),
            "Scepter, one thread": lambda: fastmath.mandelbrot_1(*m),
            "Scepter, `par for`": lambda: fastmath.mandelbrot(*m),
        },
        args.runs,
    )
    pairs = race(
        {
            "Python": lambda: distances(rows),
            "NumPy, f32": lambda: distances_np(x32),
            "Scepter, the same loops over lists": lambda: fastmath.distances(rows),
            "Scepter, tensors, f32": lambda: fastmath.distances_of(x32),
        },
        args.runs,
    )

    def add(a: int, b: int) -> int:
        return a + b

    small = np.ones((2, 2), dtype="float32")
    names = {"add": add, "m": fastmath, "numpy_way": distances_np, "x": small}
    calls = per_call(
        {
            "a function of Python with two numbers": "add(1, 2)",
            "`nothing()` of Scepter": "m.nothing()",
            "`add(1, 2)` of Scepter": "m.add(1, 2)",
            "`distances_of(x)` of a 2 x 2 array in Scepter": "m.distances_of(x)",
            "the same in NumPy": "numpy_way(x)",
        },
        names,
        args.runs,
    )
    version = subprocess.run([str(EXE), "--version"], capture_output=True, text=True).stdout.strip()
    lines = [
        "# Scepter called from Python",
        "",
        f"{time.strftime('%Y-%m-%d')}, {version}, Python {platform.python_version()}, NumPy"
        f" {np.__version__}, {platform.processor() or platform.machine()}, {args.runs} runs of each"
        " (5 of what takes longer than half a second), taking turns.",
        f"`python bench/phase6/python_modules.py --runs {args.runs}`.",
        "",
        *table(f"Mandelbrot set, {WIDTH} x {HEIGHT} points, at most {LIMIT} steps", pictures),
        *table(f"Distances between {ROWS} points with {COLUMNS} coordinates", pairs),
        *calls,
    ]
    text = "\n".join(lines).rstrip() + "\n"
    print(text)
    if args.out:
        args.out.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
