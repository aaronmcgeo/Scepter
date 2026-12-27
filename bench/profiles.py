"""What `scepter build --use-profile` brings (docs/profiles.md).

    python bench/profiles.py [--runs 25] [--only fib,tokenizer]

Every program is built twice: as always with --release, and with the counts of one run. The two take
turns in random order, on one fast core: a laptop with fast and slow cores moves programs between
them, and that makes more of a difference than any profile. The output has to be the same.

The tokenizer and the JSON reader need the files of tools/download_models.py.
"""

from __future__ import annotations

import argparse
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parent.parent
MODELS = Path(os.environ.get("SCEPTER_MODELS", ROOT.parent / "scepter-models"))
OUT = ROOT / "target" / "scepter" / "profiles"
EXE = ".exe" if os.name == "nt" else ""
COMPILER = ROOT / "target" / "debug" / f"scepter{EXE}"
TOKENIZER = MODELS / "qwen2.5-0.5b" / "tokenizer.json"
TEXT = OUT / "text.txt"
# Name: the program, what it is given while counting, and what it is given on the clock.
PROGRAMS: dict[str, tuple[str, list[str], list[str]]] = {
    name: (f"bench/{name}.scep", [], [])
    for name in ("fib", "fannkuch", "binary_trees", "mandelbrot", "nbody", "spectral_norm")
}
PROGRAMS["JSON reader"] = (
    "bench/phase5/json_parse.scep",
    [str(MODELS / "smollm2-135m" / "tokenizer.json")],
    [str(TOKENIZER)],
)
# Counted with the text of one model's tokenizer, measured with another one.
PROGRAMS["tokenizer"] = (
    "tests/llm/tokens.scep",
    [str(MODELS / "smollm2-135m" / "tokenizer.json"), "speed", str(TEXT)],
    [str(TOKENIZER), "speed", str(TEXT)],
)


def build(source: str, out: Path, *options: str) -> None:
    cmd = [str(COMPILER), "build", "--release", source, "-o", str(out), *options]
    subprocess.run(cmd, cwd=ROOT, check=True)


def once(exe: Path, args: list[str]) -> tuple[float, str]:
    start = time.perf_counter()
    r = subprocess.run([str(exe), *args], capture_output=True, text=True, check=True)
    ms = (time.perf_counter() - start) * 1000
    if "speed" in args:  # it has a clock of its own, without the loading; the times are no output
        ms, _, *rest = (float(v) for v in r.stdout.splitlines()[1].split())
        return ms, str(rest)
    return ms, r.stdout


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=25)
    ap.add_argument("--only", type=lambda s: s.split(","), default=list(PROGRAMS))
    ap.add_argument("--core", type=int, default=2, help="the processor that everything runs on")
    args = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    TEXT.write_text(
        "".join(p.read_text(encoding="utf-8") for p in sorted((ROOT / "docs").glob("*.md"))),
        encoding="utf-8",
    )
    print("| Program | without | with a profile | faster | best of each |")
    print("| --- | --- | --- | --- | --- |", flush=True)
    for name in args.only:
        source, train, given = PROGRAMS[name]
        if not all(Path(p).exists() for p in (*train, *given) if p.endswith((".json", ".txt"))):
            print(f"| {name} | skipped: the files are not there |")
            continue
        stem = OUT / name.replace(" ", "_")
        plain, counting, faster = (
            stem.with_name(f"{stem.name}-{k}{EXE}") for k in ("plain", "counting", "faster")
        )
        counts = stem.with_suffix(".profile")
        counts.unlink(missing_ok=True)
        build(source, plain)
        build(source, counting, "--profile", "--profile-file", str(counts))
        subprocess.run([str(counting), *train], capture_output=True, check=True)
        build(source, faster, "--use-profile", "--profile-file", str(counts))
        me = psutil.Process()
        before = me.cpu_affinity()
        me.cpu_affinity([args.core])  # the programs inherit it
        times: dict[Path, list[float]] = {plain: [], faster: []}
        said = set()
        for i in range(args.runs + 1):
            for exe in random.sample([plain, faster], 2):
                ms, out = once(exe, given)
                said.add(out)
                if i > 0:  # the first ones only warm up
                    times[exe].append(ms)
        me.cpu_affinity(before)
        if len(said) != 1:
            sys.exit(f"{name}: with a profile it prints something else")
        a, b = (statistics.median(times[e]) for e in (plain, faster))
        best = min(times[plain]) / min(times[faster])
        cells = [name, f"{a:.1f} ms", f"{b:.1f} ms", f"**{a / b:.2f}x**", f"{best:.2f}x"]
        print("| " + " | ".join(cells) + " |", flush=True)


if __name__ == "__main__":
    main()
