"""Measure the Atom Economy optimizations: write the tables of docs/atom-economy-report.md.

For each program it compiles twice, with `--no-rc-opt` (layer 1: plain reference counting) and
without (layer 2), and records:
  * static `dup` + `drop` instructions in the SIR (`check --dump-sir`);
  * executed count changes (runtime built with -DSCT_COUNT_RC), heap allocations, free-list reuse
    (including in-place string appends), objects placed on the stack, and the peak number of live
    heap objects (`SCEPTER_STATS=1`);
  * release-build wall time, best of N runs (no counting compiled in).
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
    "bench/fib.sct",
    "bench/matmul.sct",
    "bench/matmul2d.sct",
    "examples/15_matmul_lists.sct",
    "examples/19_particles.sct",
    "tests/memory/01_string_building.sct",
    "tests/memory/05_nested_lists.sct",
    "tests/memory/07_enum_trees.sct",
    "tests/memory/10_many_short_lived.sct",
    "tests/memory/12_huge_list.sct",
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


def measure(prog: str, opt: bool, runs: int, tmp: Path) -> dict[str, float]:
    flag = [] if opt else ["--no-rc-opt"]
    sir = scepter("check", prog, "--dump-sir", *flag)
    static = len(re.findall(r"^\s+(?:dup|drop) ", sir.stdout, re.M))
    counted = scepter(
        "run",
        prog,
        "--release",
        *flag,
        env={"SCEPTER_STATS": "1", "SCEPTER_CFLAGS": "-DSCT_COUNT_RC"},
    )
    stats, ops = STATS.search(counted.stderr), RC_OPS.search(counted.stderr)
    if counted.returncode != 0 or stats is None or ops is None:
        sys.exit(f"atom_report: {prog} failed:\n{counted.stderr}")
    exe = tmp / f"p_{abs(hash((prog, opt)))}{'.exe' if os.name == 'nt' else ''}"
    built = scepter("build", prog, "--release", *flag, "-o", str(exe))
    if built.returncode != 0:
        sys.exit(f"atom_report: building {prog} failed:\n{built.stderr}")
    best = float("inf")
    for _ in range(runs):
        t0 = time.perf_counter()
        subprocess.run([str(exe)], capture_output=True, check=True)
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


def pct(before: float, after: float) -> str:
    if before == 0:
        return "-"
    return f"{(after - before) / before * 100:+.0f}%"


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--out", type=Path, default=ROOT / "docs" / "atom-economy-report.md")
    args = ap.parse_args()
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        for prog in PROGRAMS:
            b = measure(prog, False, args.runs, Path(tmp))
            a = measure(prog, True, args.runs, Path(tmp))
            rows.append((prog, b, a))
            print(f"{prog}: rc ops {b['ops']} -> {a['ops']}, {b['ms']:.1f} -> {a['ms']:.1f} ms")
    lines = [
        MARKER,
        "",
        "| Program | static dup+drop | executed count changes | heap allocations | reused "
        "| on stack | peak live | time (release) |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for prog, b, a in rows:
        lines.append(
            f"| `{prog}` | {b['static']} → {a['static']} | {b['ops']:,} → {a['ops']:,} "
            f"({pct(b['ops'], a['ops'])}) | {b['allocs']:,} → {a['allocs']:,} | "
            f"{b['reuses']:,} → {a['reuses']:,} | {b['stack']:,} → {a['stack']:,} | "
            f"{b['peak']:,} → {a['peak']:,} | {b['ms']:.1f} → {a['ms']:.1f} ms |"
        )
    lines += [
        "",
        f"Each cell: layer 1 (`--no-rc-opt`) → layer 2. Time: best of {args.runs} runs.",
        "",
    ]
    text = args.out.read_text(encoding="utf-8") if args.out.exists() else MARKER + "\n"
    head = text.split(MARKER)[0]
    args.out.write_text(head + "\n".join(lines), encoding="utf-8", newline="\n")
    print(f"atom_report: wrote {args.out.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
