"""Measure the `par for` speedup (P3-M7): bench/par/mandel_par.scep, release build, on 1, 2, 4 and
all threads (SCEPTER_THREADS), best of 5 runs each, for both back ends. Prints a Markdown table.

Usage: python bench/par/measure.py
"""

from __future__ import annotations

import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
PROG = "bench/par/mandel_par.scep"


def build(backend: str) -> Path:
    out = ROOT / "target" / "scepter" / f"mandel_par_{backend}{'.exe' if os.name == 'nt' else ''}"
    cmd = [str(EXE), "build", PROG, "--release", "--backend", backend, "-o", str(out)]
    subprocess.run(cmd, cwd=ROOT, check=True)
    return out


def best(exe: Path, threads: str) -> tuple[float, str]:
    env = {**os.environ}
    if threads:
        env["SCEPTER_THREADS"] = threads
    times, out = [], ""
    for _ in range(5):
        t = time.perf_counter()
        out = subprocess.run([str(exe)], env=env, capture_output=True, text=True, check=True).stdout
        times.append(time.perf_counter() - t)
    return min(times), out.strip()


def main() -> int:
    print(f"logical cores: {os.cpu_count()}")
    print("| back end | threads | time (s) | speedup | output |")
    print("|---|---|---|---|---|")
    for backend in ("c", "llvm"):
        exe = build(backend)
        base = 0.0
        for threads in ("1", "2", "4", ""):
            t, out = best(exe, threads)
            base = base or t
            label = threads or f"all ({os.cpu_count()})"
            print(f"| {backend} | {label} | {t:.3f} | {base / t:.2f}x | {out} |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
