"""Measure the Atom Economy optimizations: write the tables of docs/atom-economy-report.md.

For each program it compiles twice, with `--no-rc-opt` (layer 1: plain reference counting) and
without (layer 2), and records:
  * static `dup` + `drop` instructions in the SIR (`check --dump-sir`);
  * executed count changes (runtime built with -DSCT_COUNT_RC), heap allocations, free-list reuse
    (including in-place string appends), objects placed on the stack, and the peak number of live
    heap objects (`SCEPTER_STATS=1`);
  * release-build wall time, best of N runs (no counting compiled in), on the default back end.
Counts are taken from a C back end build (LLVM emits its count changes inline, uncounted).
Everything is measured on this machine when the script runs; nothing is estimated.

Usage: python tools/atom_report.py [--runs 5] [--out docs/atom-economy-report.md]
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
PROGRAMS = [
    "bench/nbody.scep",
    "bench/spectral_norm.scep",
    "bench/binary_trees.scep",
    "bench/fannkuch.scep",
    "bench/mandelbrot.scep",
    "bench/word_freq.scep",
    "bench/fib.scep",
    "bench/matmul.scep",
    "bench/matmul2d.scep",
    "examples/15_matmul_lists.scep",
    "examples/19_particles.scep",
    "tests/memory/01_string_building.scep",
    "tests/memory/05_nested_lists.scep",
    "tests/memory/07_enum_trees.scep",
    "tests/memory/10_many_short_lived.scep",
    "tests/memory/12_huge_list.scep",
]
STATS = re.compile(
    r"(\d+) allocations, (\d+) frees, (\d+) reused from a free list, "
    r"peak (\d+) objects alive, (\d+) on the stack"
)
RC_OPS = re.compile(r"(\d+) reference count operations")
MARKER = "<!-- tables -->"


def scepter(*args: str, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(EXE), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        env={**os.environ, **(env or {})},
        timeout=600,
    )


# A run that takes longer is reported as not finished (word_freq without in-place string appends
# copies its 2.5 MB text on every append: quadratic, hours).
LIMIT_S = 60


def build(prog: str, flags: list[str], exe: Path, env: dict[str, str] | None = None) -> None:
    built = scepter("build", prog, "--release", *flags, "-o", str(exe), env=env)
    if built.returncode != 0:
        sys.exit(f"atom_report: building {prog} failed:\n{built.stderr}")


def measure(prog: str, opt: bool, runs: int, tmp: Path) -> dict[str, float | None]:
    flag = [] if opt else ["--no-rc-opt"]
    sir = scepter("check", prog, "--dump-sir", *flag)
    static = len(re.findall(r"^\s+(?:dup|drop) ", sir.stdout, re.M))
    suffix = ".exe" if os.name == "nt" else ""
    counting = tmp / f"c_{abs(hash((prog, opt)))}{suffix}"
    # Counted on the C back end: the LLVM back end writes its count changes inline in the IR, where
    # -DSCT_COUNT_RC cannot reach them (the counts are a property of the SIR, the same on both).
    build(prog, [*flag, "--backend", "c"], counting, env={"SCEPTER_CFLAGS": "-DSCT_COUNT_RC"})
    try:
        counted = subprocess.run(
            [str(counting)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            env={**os.environ, "SCEPTER_STATS": "1"},
            timeout=LIMIT_S,
        )
    except subprocess.TimeoutExpired:
        none = dict.fromkeys(["ops", "allocs", "reuses", "stack", "peak", "ms"])
        return {"static": static, **none}
    stats, ops = STATS.search(counted.stderr), RC_OPS.search(counted.stderr)
    if counted.returncode != 0 or stats is None or ops is None:
        sys.exit(f"atom_report: {prog} failed:\n{counted.stderr}")
    exe = tmp / f"p_{abs(hash((prog, opt)))}{suffix}"
    build(prog, flag, exe)
    best = float("inf")
    for _ in range(runs):
        t0 = time.perf_counter()
        subprocess.run([str(exe)], cwd=ROOT, capture_output=True, check=True, timeout=LIMIT_S)
        best = min(best, time.perf_counter() - t0)
    allocs, _frees, reuses, peak, stack = (int(x) for x in stats.groups())
    return {
        "static": static,
        "ops": int(ops.group(1)),
        "allocs": allocs,
        "reuses": reuses,
        "stack": stack,
        "peak": peak,
        "ms": best * 1000,
    }


def pct(before: float | None, after: float | None) -> str:
    if not before or after is None:
        return "-"
    return f"{(after - before) / before * 100:+.0f}%"


def num(x: float | None) -> str:
    return "not finished" if x is None else f"{int(x):,}"


def ms(x: float | None) -> str:
    return f"> {LIMIT_S} s" if x is None else f"{x:.1f} ms"


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--out", type=Path, default=ROOT / "docs" / "atom-economy-report.md")
    args = ap.parse_args()
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        for prog in PROGRAMS:
            print(f"measuring {prog} ...", flush=True)
            b = measure(prog, False, args.runs, Path(tmp))
            a = measure(prog, True, args.runs, Path(tmp))
            rows.append((prog, b, a))
            print(f"  rc ops {num(b['ops'])} -> {num(a['ops'])}, {ms(b['ms'])} -> {ms(a['ms'])}")
    lines = [
        MARKER,
        "",
        "| Program | static dup+drop | executed count changes | heap allocations | reused "
        "| on stack | peak live | time (release) |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for prog, b, a in rows:
        lines.append(
            f"| `{prog}` | {b['static']} → {a['static']} | {num(b['ops'])} → {num(a['ops'])} "
            f"({pct(b['ops'], a['ops'])}) | {num(b['allocs'])} → {num(a['allocs'])} | "
            f"{num(b['reuses'])} → {num(a['reuses'])} | {num(b['stack'])} → {num(a['stack'])} | "
            f"{num(b['peak'])} → {num(a['peak'])} | {ms(b['ms'])} → {ms(a['ms'])} |"
        )
    lines += [
        "",
        f"Each cell: layer 1 (`--no-rc-opt`) → layer 2. Time: best of {args.runs} runs. "
        f'"not finished": still running after {LIMIT_S} s, stopped.',
        "",
    ]
    text = args.out.read_text(encoding="utf-8") if args.out.exists() else MARKER + "\n"
    head = text.split(MARKER)[0]
    args.out.write_text(head + "\n".join(lines), encoding="utf-8", newline="\n")
    print(f"atom_report: wrote {args.out.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
