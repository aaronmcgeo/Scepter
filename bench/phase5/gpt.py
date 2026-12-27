"""Two GPTs, with 1.8 and 25 million parameters: a training step and a forward pass.

    python bench/phase5/gpt.py [--threads 8] [--turns 5] [--steps 5] [--rest 3] [--no-gpu]

Scepter on the CPU, Scepter on the GPU (Vulkan) and PyTorch on the CPU take turns in random order,
as programs of their own: the ones of bench/phase4. PyTorch has no way to use this kind of GPU.
A turn takes 5 steps to warm up and then `steps` on the clock. Shown are the median and the range of
all timed steps, in milliseconds.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "bench" / "phase4"))
from ab import alone  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
OUT = ROOT / "target" / "scepter" / f"bench-gpt{EXE}"
NAMES = {"cpu": "Scepter, CPU", "gpu": "Scepter, GPU (Vulkan)", "torch": "PyTorch, CPU"}
Times = dict[tuple[str, str], list[float]]


def turn(who: str, large: bool, threads: int, steps: int) -> list[tuple[str, float]]:
    if who == "torch":
        script = str(ROOT / "bench" / "phase4" / "torch_bench.py")
        cmd = [sys.executable, script, "gpt", "--threads", str(threads), "--steps", str(steps)]
        cmd += ["--large"] if large else []
    else:
        cmd = [str(OUT), who, "x" * steps] + (["large"] if large else [])
    env = os.environ | {"SCEPTER_THREADS": str(threads)}
    text = subprocess.run(cmd, capture_output=True, text=True, check=True, env=env).stdout
    rows = []
    for line in text.splitlines():
        if who == "torch":
            row = json.loads(line)
            rows += [(row["name"], ms) for ms in row["ms"]]
        elif not line.startswith("peak"):
            name, ms = line.split()
            rows.append((name, float(ms)))
    return rows


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--threads", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--turns", type=int, default=5)
    ap.add_argument("--steps", type=int, default=5)
    ap.add_argument("--rest", type=float, default=3, help="seconds before each turn")
    ap.add_argument("--no-gpu", action="store_true")
    args = ap.parse_args()
    lock = alone()
    os.environ.setdefault("SCEPTER_TUNE", "off")  # the settings that everybody starts with
    compiler = ROOT / "target" / "debug" / f"scepter{EXE}"
    source = str(ROOT / "bench" / "phase4" / "gpt.scep")
    OUT.parent.mkdir(exist_ok=True)
    subprocess.run([str(compiler), "build", "--release", source, "-o", str(OUT)], check=True)
    engines = [e for e in NAMES if e != "gpu" or not args.no_gpu]
    print(f"{args.threads} threads, {args.turns * args.steps} timed steps each, milliseconds\n")
    print("| GPT | | " + " | ".join(NAMES[e] for e in engines) + " | CPU, against PyTorch |")
    print("| --- | --- |" + " --- |" * (len(engines) + 1), flush=True)
    for large in (False, True):
        got: Times = {}
        for _ in range(args.turns):
            for who in random.sample(engines, len(engines)):
                time.sleep(args.rest)
                for name, ms in turn(who, large, args.threads, args.steps):
                    got.setdefault((name, who), []).append(ms)
        for name, what in (("gpt_train", "training step"), ("gpt_infer", "forward pass")):
            cells = ["25M" if large else "1.8M", what]
            for who in engines:
                ms = got[name, who]
                cells.append(f"{statistics.median(ms):.0f} ({min(ms):.0f} to {max(ms):.0f})")
            ours, theirs = (statistics.median(got[name, who]) for who in ("cpu", "torch"))
            print("| " + " | ".join([*cells, f"**{theirs / ours:.2f}x**"]) + " |", flush=True)
    lock.close()


if __name__ == "__main__":
    main()
