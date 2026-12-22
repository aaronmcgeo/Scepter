"""Orb against PyTorch on this machine: the same models and batches, the same number of threads.

    python bench/phase4/run.py [--steps 30] [--threads 6,8] [--rounds 4]

The two take turns, `rounds` times, so that a slow moment of the machine does not hit only one.
Writes bench/RESULTS-phase4.md: medians, with the fastest and slowest tenth.
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import statistics
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
Times = dict[str, list[float]]


def scepter(what: str, threads: int, steps: int, out: Times) -> None:
    cmd = [str(EXE), "run", "--release", str(HERE / f"{what}.sct"), "--", "cpu", "x" * steps]
    env = os.environ | {"SCEPTER_THREADS": str(threads)}
    r = subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT, env=env, check=True)
    for line in r.stdout.splitlines():
        name, value = line.split()
        if name != "peak":
            out[name].append(float(value))


def pytorch(what: str, threads: int, steps: int, out: Times) -> None:
    script = str(HERE / "torch_bench.py")
    cmd = [sys.executable, script, what, "--threads", str(threads), "--steps", str(steps)]
    r = subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT, check=True)
    for line in r.stdout.splitlines():
        row = json.loads(line)
        out[row["name"]] += row["ms"]


def show(ms: list[float]) -> str:
    ms = sorted(ms)
    k = len(ms) // 10
    return f"{statistics.median(ms):.2f} ({ms[k]:.2f} to {ms[-1 - k]:.2f})"


def main() -> None:
    import torch

    ap = argparse.ArgumentParser()
    ap.add_argument("--steps", type=int, default=30)
    ap.add_argument("--threads", default="6,8")
    ap.add_argument("--rounds", type=int, default=4)
    ap.add_argument("--rest", type=int, default=15, help="seconds before each run")
    args = ap.parse_args()
    subprocess.run(["cargo", "build", "-p", "scepter-driver"], cwd=ROOT, check=True)
    text = [
        "# Phase 4 benchmarks: Orb and PyTorch on the CPU",
        "",
        "Written by `python tasks.py bench-phase4` (bench/phase4/run.py).",
        "",
        f"- Machine: {platform.processor()}, {os.cpu_count()} logical cores, {platform.platform()}",
        f"- PyTorch {torch.__version__}, Scepter release build",
        f"- {args.rounds} rounds of {args.steps} timings each, taking turns, after 5 warm-up steps "
        f"and {args.rest} s of rest",
        "- Milliseconds: median (fastest tenth to slowest tenth). Ratio above 1: Orb is slower.",
        "",
    ]
    for threads in (int(t) for t in args.threads.split(",")):
        ours: Times = defaultdict(list)
        theirs: Times = defaultdict(list)
        for turn in range(args.rounds):
            for what in ("matmul", "mlp", "gpt"):
                # A laptop chip slows down when it gets hot: rest before each, and swap who starts.
                turns = [(scepter, ours), (pytorch, theirs)]
                for side, out in turns if turn % 2 == 0 else reversed(turns):
                    time.sleep(args.rest)
                    side(what, threads, args.steps, out)
        text += [
            f"## {threads} threads",
            "",
            "| | Orb | PyTorch | Ratio |",
            "| --- | --- | --- | --- |",
        ]
        for name, ms in ours.items():
            ratio = statistics.median(ms) / statistics.median(theirs[name])
            text.append(f"| {name} | {show(ms)} | {show(theirs[name])} | {ratio:.2f} |")
        text.append("")
        print("\n".join(text[-len(ours) - 5 :]), flush=True)
    # The analysis below the tables is written by hand: keep it (and check that it still holds).
    results = ROOT / "bench" / "RESULTS-phase4.md"
    old = results.read_text(encoding="utf-8") if results.exists() else ""
    analysis = old[old.index("## Analysis") :] if "## Analysis" in old else ""
    results.write_text("\n".join(text) + "\n" + analysis, encoding="utf-8")


if __name__ == "__main__":
    main()
