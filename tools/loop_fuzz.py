"""Fuzz the loop pass (compiler/scepter-ir/src/loops.rs): random `range` loops that read and write
lists at affine indices, where two names may be the same list and some indices go out of range.

Every program must print the same, and fail the same way at the same place, as the prototype: a
guard that is too generous would read past a list or reorder a store with a load.

Usage: python tools/loop_fuzz.py [--count 100] [--seed 1] [--backend c|llvm]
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


def index(r: random.Random, var: str, size: int) -> str:
    """An index that usually fits a list of `size` items when `var` runs over 0..size."""
    c = r.choice([0, 0, 0, 1, 1, 2, 3])
    return r.choice(
        [
            var,
            var,
            var,
            f"{var} + {c}",
            f"{var} - {c}",
            f"{size - 1} - {var}",
            f"{var} * p",
            f"{var} * p + {c}",
            f"{var} * p - q",
            f"q + {var}",
            f"{c}",
            "q",
            f"{var} // 2",
        ]
    )


def body(r: random.Random, size: int) -> list[str]:
    out = []
    lists = ["a", "b", "c", "m[q]", f"m[{r.randrange(4)}]"]
    for _ in range(r.randrange(1, 4)):
        kind = r.randrange(5)
        src = " + ".join(
            f"{r.choice(lists)}[{index(r, 'i', size)}]" for _ in range(r.randrange(1, 3))
        )
        dst = f"{r.choice(lists)}[{index(r, 'i', size)}]"
        if kind <= 1:
            out.append(f"{dst} = {src} * 0.5")
        elif kind == 2:
            out.append(f"{dst} += {src}")
        elif kind == 3:
            out.append(f"s += {src}")
        else:
            out += [f"if i % 2 == {r.randrange(2)}:", f"    {dst} = {src} - 1.0"]
    if r.random() < 0.1:
        out.append("a.append(s)")
    if r.random() < 0.1:
        out.append("q = (q + 1) % 3")
    return out


def program(seed: int) -> str:
    r = random.Random(seed)
    lines = [
        "def make(n: i64, k: f64) -> list[f64]:",
        "    xs: list[f64] = []",
        "    for i in range(n):",
        "        xs.append(f64(i * 7 % 5) + k)",
        "    return xs",
        "",
    ]
    loops = r.randrange(1, 4)
    size = r.randrange(3, 12)
    for k in range(loops):
        lo = r.choice(["0", "0", "0", "1", "q", "2"])
        hi = r.choice(["len(a)", "len(b)", "n", "n - 1", "n - p", str(size), str(size + 1)])
        lines += [
            f"def loop{k}(a: list[f64], b: list[f64], c: list[f64], m: list[list[f64]],",
            "    p: i64, q0: i64, n: i64) -> f64:".replace("    p", "          p"),
            "    s = 0.0",
            "    q = q0",
            f"    for i in range({lo}, {hi}):",
            *[f"        {x}" for x in body(r, size)],
            "    return s",
            "",
        ]
    lines += ["def main():", f"    n = {size}"]
    for i, name in enumerate("abc"):
        lines.append(f"    {name} = make(n + {r.choice([0, 0, 1, 5])}, {i}.25)")
    lines.append("    m = [make(n, 1.0), make(n + 1, 2.0), make(n, 3.0), make(n, 4.0)]")
    names = ["a", "a", "b", "c", "m[0]", "m[1]"]
    for _ in range(4):
        for k in range(loops):
            args = ", ".join(r.choice(names) for _ in range(3))
            p, q = r.choice([0, 1, 1, 1, 2]), r.choice([0, 0, 1, 2])
            lines += [f"    print(loop{k}({args}, m, {p}, {q}, n))", "    print(a, b, c, m)"]
    return "\n".join(lines) + "\n"


def run(cmd: list[str], env: dict[str, str]) -> tuple[int, str, str]:
    p = subprocess.run(
        cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", env=env, timeout=120
    )
    return p.returncode, p.stdout, p.stderr


def check(seed: int, tmp: Path, backend: list[str]) -> str:
    """'' when all agree, 'type error' for a program the checker rejects, else what differs."""
    path = tmp / f"loop_{seed}.scep"
    path.write_text(program(seed), encoding="utf-8", newline="\n")
    env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
    want = run([sys.executable, "-m", "scepter_proto", "run", str(path)], env)
    if want[0] == 65:
        return "type error: " + want[2][:300]
    for mode in ([], ["--release"]):
        got = run([str(EXE), "run", str(path), *mode, *backend], env)
        if got != want:
            keep = ROOT / "target" / "scepter" / path.name
            keep.parent.mkdir(exist_ok=True)
            keep.write_text(path.read_text(encoding="utf-8"), encoding="utf-8")
            return f"seed {seed} {' '.join(mode)}: see {keep}\n  want {want}\n  got  {got}"
    return ""


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--count", type=int, default=100)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--backend")
    args = ap.parse_args()
    backend = ["--backend", args.backend] if args.backend else []
    with (
        tempfile.TemporaryDirectory() as t,
        ThreadPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool,
    ):
        seeds = range(args.seed, args.seed + args.count)
        bad = [x for x in pool.map(lambda s: check(s, Path(t), backend), seeds) if x]
    for b in bad[:5]:
        print(b)
    print(f"loop_fuzz: {args.count - len(bad)}/{args.count} programs identical to the prototype")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
