"""Does Llama 3.2 1B read slower than with v0.5.0? In v0.6.0 one race said 9%, another said no.

    python bench/phase6_5/reading.py [--rounds 40] [--base v0.5.0] [--tokens 64]
                                          [--settings tuned,off]

The two versions and the old one once more take turns in random order, each as a program of its own.
Every program reads and writes once to warm up and then five times on the clock; a round counts with
the median of these. Two settings: those that `scepter tune` of each version finds (as in the race
that said 9%), and none (as most people have it). The result is the median of the ratios with a 95%
range, which comes from drawing the rounds again 4,000 times. Each version is tuned once, so the
range does not say how much the settings themselves would vary from one `scepter tune` to the next.
"Slower" is only said when that range is below 1, and the old version is not as far from itself.
"""

from __future__ import annotations

import argparse
import os
import random
import statistics as st
import subprocess
import sys
import time
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / d) for d in ("bench", "bench/phase4", "tools")]
from ab import alone, on_mains  # noqa: E402
from awake import stay_awake  # noqa: E402
from compare import compiler_of  # noqa: E402
from llm_common import MODELS  # noqa: E402
from llm_speed import others  # noqa: E402

EXE = ".exe" if os.name == "nt" else ""
WORK = ROOT / "target" / "scepter" / "reading"
MODEL = MODELS / "llama-3.2-1b-gguf" / "Llama-3.2-1B-Instruct-Q4_K_M.gguf"


def interval(ratios: list[float]) -> tuple[float, float]:
    draw = random.Random(1)
    medians = sorted(st.median(draw.choices(ratios, k=len(ratios))) for _ in range(4000))
    return medians[100], medians[3899]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=40)
    ap.add_argument("--base", default="v0.5.0")
    ap.add_argument("--tokens", type=int, default=64)
    ap.add_argument("--settings", default="tuned,off")
    args = ap.parse_args()
    if not MODEL.is_file():
        sys.exit(f"skipped: {MODEL} is not there (python tools/download_models.py)")
    stay_awake()  # the programs are built first, for minutes
    WORK.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cargo", "build", "-q", "-p", "scepter-driver"], cwd=ROOT, check=True)
    old = compiler_of(args.base)
    homes = {
        args.base: (old, old.parents[2]),
        "now": (ROOT / "target" / "debug" / f"scepter{EXE}", ROOT),
    }
    programs: dict[str, Path] = {}
    for name, (compiler, home) in homes.items():
        programs[name] = WORK / f"{name}{EXE}"
        source = home / "tests" / "llm" / "speed.scep"
        command = [str(compiler), "build", "--release", str(source), "-o", str(programs[name])]
        subprocess.run(command, cwd=home, check=True)
    lock = alone()
    others("before")
    for name, (compiler, home) in homes.items():
        env = os.environ | {"SCEPTER_TUNE": str(WORK / f"tune-{name}.json")}
        subprocess.run([str(compiler), "tune"], cwd=home, env=env, check=True, capture_output=True)
        text = Path(env["SCEPTER_TUNE"]).read_text(encoding="utf-8")
        print(name, [x.strip(" ,") for x in text.splitlines() if "_threads" in x], flush=True)
    again = f"{args.base} again"
    who = [args.base, "now", again]
    for settings in args.settings.split(","):
        got: dict[str, dict[str, list[float]]]
        got = {what: {name: [] for name in who} for what in ("read", "write")}
        for turn in range(args.rounds + 1):
            for name in random.sample(who, len(who)):
                version = name.removesuffix(" again")
                tune = "off" if settings == "off" else str(WORK / f"tune-{version}.json")
                command = [str(programs[version]), str(MODEL), "0", str(args.tokens), "24", "6"]
                time.sleep(2)
                env = os.environ | {"SCEPTER_TUNE": tune}
                once = partial(subprocess.run, command, env=env, capture_output=True, text=True)
                run = on_mains(partial(once, check=True))
                rows = [x.split() for x in run.stdout.splitlines() if x[:1].isdigit()]
                timed = [[float(v) for v in row] for row in rows][1:]
                if turn > 0:  # the first one warms up
                    got["read"][name].append(st.median(r[1] for r in timed))
                    got["write"][name].append(st.median(r[2] for r in timed))
        for what, by in got.items():
            for name in who[1:]:
                ratios = [a / b for a, b in zip(by[name], by[args.base], strict=True)]
                low, high = interval(ratios)
                speeds = (
                    f"{st.median(by[name]):.1f} against {st.median(by[args.base]):.1f} tokens/s"
                )
                times = f"{st.median(ratios):.3f} times as fast ({low:.3f} to {high:.3f})"
                print(f"{settings}, {what}: {name}: {speeds}, {times}, {len(ratios)} rounds")
                sys.stdout.flush()
    others("after")
    lock.close()


if __name__ == "__main__":
    main()
