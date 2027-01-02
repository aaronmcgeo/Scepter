"""Two programs with language models that write at the same time: how fast is each of them?

    python bench/phase6_5/two_models.py [--rounds 10] [--model qwen2.5-0.5b] [--ways "now;4 and 4"]

A way says for both programs how many threads write, and whether they may have cores of their own
(`own`; otherwise SCEPTER_PIN=off, and the system decides). All ways take turns in random order;
"now" leaves everything to the programs. Both start together. Only answers count that were written
while the other program was at work too: whoever ends first leaves the whole computer to the other.
"""

from __future__ import annotations

import argparse
import os
import random
import statistics as st
import subprocess
import sys
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / d) for d in ("bench", "bench/phase4", "tools")]
from ab import EXE, SUFFIX, alone, on_mains, stay_awake  # noqa: E402
from llm_common import MODELS  # noqa: E402

FILES = {
    "qwen2.5-0.5b": "qwen2.5-0.5b-gguf",
    "llama-3.2-1b": "llama-3.2-1b-gguf",
    "smollm2-360m": "smollm2-360m-gguf",
}
WAYS = {
    "alone": ["now"],
    "now": ["now", "now"],
    "2 own and 4": ["2 own", "4"],
    "2 own and 3": ["2 own", "3"],
    "2 and 2": ["2", "2"],
    "3 and 3": ["3", "3"],
    "4 and 4": ["4", "4"],
}
ANSWERS, LENGTH = 8, 32


def start(exe: Path, model: Path, how: str) -> subprocess.Popen[str]:
    """0 threads: the program decides."""
    threads, _, own = how.partition(" ")
    args = ["0"] if how == "now" else ["8"]
    args += ["8", str(LENGTH), str(ANSWERS)] + ([] if how == "now" else [threads])
    env = os.environ | ({} if how == "now" or own else {"SCEPTER_PIN": "off"})
    return subprocess.Popen(
        [str(exe), str(model), *args], env=env, stdout=subprocess.PIPE, text=True
    )


def together(exe: Path, model: Path, ways: list[str]) -> list[float]:
    """Tokens per second of each program, the slower one first."""
    programs = [start(exe, model, how) for how in ways]
    answers: list[list[tuple[float, float]]] = []  # when each one began and ended, in ms
    for p in programs:
        out, _ = p.communicate(timeout=300)
        if p.returncode != 0:
            sys.exit(f"exit code {p.returncode}: {out}")
        lines = [x.split() for x in out.splitlines()]
        clock = next(float(x[1]) for x in lines if x[0] == "open")
        mine = []
        for read, _speed, write in ([float(v) for v in x] for x in lines if x[0][0].isdigit()):
            begin = clock + read
            clock = begin + (LENGTH - 1) / write * 1000
            mine.append((begin, clock))
        answers.append(mine[1:])  # the first one loads the pages of the file
    begin, end = max(a[0][0] for a in answers), min(a[-1][1] for a in answers)
    speeds = []
    for mine in answers:
        times = [b - a for a, b in mine if a >= begin - 1 and b <= end + 1]
        if not times:
            sys.exit(f"{ways}: no answer while both were writing: {answers}")
        speeds.append(len(times) * (LENGTH - 1) / sum(times) * 1000)
    return sorted(speeds)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=10)
    ap.add_argument("--model", default="qwen2.5-0.5b", choices=list(FILES))
    ap.add_argument("--ways", default=";".join(WAYS))
    args = ap.parse_args()
    stay_awake()
    ways = args.ways.split(";")
    model = next((MODELS / FILES[args.model]).glob("*[qQ]4_[kK]_[mM].gguf"))
    exe = ROOT / "target" / "scepter" / f"two-models{SUFFIX}"
    subprocess.run(["cargo", "build", "-q", "-p", "scepter-driver"], cwd=ROOT, check=True)
    source = str(ROOT / "tests" / "llm" / "speed.scep")
    cmd = [str(EXE), "build", "--release", source, "-o", str(exe)]
    subprocess.run(cmd, cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    lock = alone()
    got: dict[str, list[list[float]]] = {way: [] for way in ways}
    for turn in range(args.rounds + 1):
        for way in random.sample(ways, len(ways)):
            speeds = on_mains(partial(together, exe, model, WAYS[way]))
            if turn > 0:  # the first one warms up
                got[way].append(speeds)
        print(f"round {turn} of {args.rounds}", file=sys.stderr, flush=True)
    lock.close()
    print(f"{args.model}, tokens per second, {args.rounds} rounds, median (lowest to highest)\n")
    print("| Threads that write | the slower one | the faster one | both together |")
    print("| --- | --- | --- | --- |")
    for way, all_ in got.items():
        cells = []
        for values in ([x[0] for x in all_], [x[-1] for x in all_], [sum(x) for x in all_]):
            cells.append(f"{st.median(values):.1f} ({min(values):.1f} to {max(values):.1f})")
        print(f"| {way} | {' | '.join(cells)} |")


if __name__ == "__main__":
    main()
