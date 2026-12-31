"""Does it help to put functions and loops at round addresses? For all programs, not for one.

    python bench/phase6_5/placement.py [--rounds 40] [--only fannkuch,fib]
                                            [--rules "loops 32; loops 64"] [--core 0]

`fannkuch` became 9% slower in v0.6.0 without a changed instruction: the same bytes stand at
another address. This tries general rules of placement on every program that is raced against C. A
rule is worth keeping only if the geometric mean of all programs gets better and no single one gets
slower.

Every rule is given to the linker (lld), because with link-time optimization the machine code is
made there. All builds of a program take turns in random order; "today" is there twice, which shows
the noise. A processor with fast and slow cores can like a rule on one kind and not on the other:
`--core` ties the programs to one core (not on macOS).
"""

from __future__ import annotations

import argparse
import math
import os
import random
import statistics as st
import subprocess
import sys
import time
from functools import partial
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / d) for d in ("bench", "bench/phase4", "tools")]
from ab import alone, code, on_mains  # noqa: E402
from awake import stay_awake  # noqa: E402
from run_bench import BENCHMARKS  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
SCEPTER = ROOT / "target" / "debug" / f"scepter{EXE}"
WORK = ROOT / "target" / "scepter" / "placement"
# The numbers are powers of two: 5 is 32 bytes, 6 is 64.
RULES = {
    "today": "",
    "functions 32": "-align-all-functions=5",
    "functions 64": "-align-all-functions=6",
    "loops 32": "-align-loops=32",
    "loops 64": "-align-loops=64",
    "functions 64, loops 32": "-align-all-functions=6 -align-loops=32",
    "jump targets 16": "-align-all-nofallthru-blocks=4",
    "jump targets 32": "-align-all-nofallthru-blocks=5",
    "cold parts apart": "-hot-cold-split=true",
    "cold parts apart, functions 64": "-hot-cold-split=true -align-all-functions=6",
}


def build(program: str, rule: str, options: str) -> Path:
    out = WORK / f"{program}-{rule.replace(', ', '-').replace(' ', '_')}{EXE}"
    flags = " ".join(f"-Wl,-mllvm,{o}" for o in options.split())
    command = [str(SCEPTER), "build", "--release", f"bench/{program}.scep", "-o", str(out)]
    # Not as in the tests: clang warns about options for the linker when it only compiles.
    env = os.environ | {"SCEPTER_CFLAGS": flags, "SCEPTER_WERROR": "0"}
    r = subprocess.run(command, cwd=ROOT, env=env, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"{program}, {rule}:\n{r.stderr[-1500:]}")
    return out


def once(exe: Path) -> float:
    start = time.perf_counter()
    subprocess.run([str(exe)], cwd=ROOT, stdout=subprocess.DEVNULL, check=True)
    return time.perf_counter() - start


def quarter(values: list[float]) -> tuple[float, float]:
    s = sorted(values)
    return s[len(s) // 4], s[3 * len(s) // 4]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=40)
    ap.add_argument("--only", default="")
    ap.add_argument("--rules", default="; ".join(RULES), help="between them a ;")
    ap.add_argument("--core", type=int)
    args = ap.parse_args()
    rules = {"today": ""} | {r: RULES[r] for r in args.rules.split("; ")}
    programs = [p for p in BENCHMARKS if not args.only or p in args.only.split(",")]
    stay_awake()
    WORK.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cargo", "build", "-q", "-p", "scepter-driver"], cwd=ROOT, check=True)
    exes = {(p, r): build(p, r, o) for p in programs for r, o in rules.items()}
    same = {p: [r for r in rules if r != "today" and same_code(exes, p, r)] for p in programs}
    lock = alone()  # noqa: F841  (nobody else measures meanwhile)
    if args.core is not None:
        psutil.Process().cpu_affinity([args.core])  # the programs inherit it
    who = [*rules, "today again"]
    ratios: dict[str, dict[str, float]] = {r: {} for r in who}
    print("| Program | Rule | Time / today | Middle half |\n| --- | --- | --- | --- |")
    for program in programs:
        times: dict[str, list[float]] = {r: [] for r in who}
        for turn in range(args.rounds + 1):
            for rule in random.sample(who, len(who)):
                exe = exes[program, rule.removesuffix(" again")]
                seconds = on_mains(partial(once, exe))
                if turn > 0:  # the first one warms up
                    times[rule].append(seconds)
        for rule in who[1:]:
            each = [a / b for a, b in zip(times[rule], times["today"], strict=True)]
            ratios[rule][program] = st.median(each)
            low, high = quarter(each)
            note = " (the same file)" if rule in same[program] else ""
            print(f"| {program} | {rule}{note} | {st.median(each):.3f} | {low:.3f} to {high:.3f} |")
        sys.stdout.flush()
    print("\n| Rule | All programs | Best | Worst |\n| --- | --- | --- | --- |")
    for rule in who[1:]:
        by = ratios[rule]
        mean = math.exp(st.fmean(math.log(x) for x in by.values()))
        best, worst = min(by, key=by.__getitem__), max(by, key=by.__getitem__)
        print(
            f"| {rule} | {mean:.3f} | {best} {by[best]:.3f} | {worst} {by[worst]:.3f} |", flush=True
        )


def same_code(exes: dict[tuple[str, str], Path], program: str, rule: str) -> bool:
    return code(exes[program, rule]) == code(exes[program, "today"])


if __name__ == "__main__":
    main()
