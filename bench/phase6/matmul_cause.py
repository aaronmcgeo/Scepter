"""Why is a product of two matrices slower than PyTorch's on some processors? Tries one explanation after the other.

It needs a `scepter` program (v0.5.0 or newer) and PyTorch, and takes about 15 minutes.

    python matmul_cause.py --scepter target/debug/scepter --out results.md [--quick]

Everything takes turns in random order. A number is the median of the medians of all rounds, in brackets the fastest and the
slowest round. GFLOP/s are 2 * n^3 / time.
"""
# ruff: noqa: E501

from __future__ import annotations

import argparse
import os
import random
import re
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PROGRAM = """import orb
from std import env, time


def main():
    n = i64_of(env.args()[0])
    steps = i64_of(env.args()[1])
    a = orb.randn(1, n, n)
    b = orb.randn(2, n, n)
    watch = time.stopwatch()
    for i in range(steps + 3):
        watch.restart()
        (a @ b)[0][0].item()
        if i >= 3:
            print(watch.elapsed_ms())


def i64_of(text: str) -> i64:
    n = 0
    for d in split(text, ""):
        n = n * 10 + find("0123456789", d)
    return n
"""
TORCH = """import sys, time, torch
n, steps, threads = map(int, sys.argv[1:4])
torch.set_num_threads(threads)
a, b = torch.randn(n, n), torch.randn(n, n)
for i in range(steps + 3):
    t = time.perf_counter()
    (a @ b)[0][0].item()
    if i >= 3:
        print((time.perf_counter() - t) * 1000)
"""
out: list[str] = []


def say(text: str = "") -> None:
    print(text, flush=True)
    out.append(text)


def shell(command: str) -> str:
    done = subprocess.run(command, shell=True, capture_output=True, text=True, errors="replace")
    return (done.stdout + done.stderr).strip()


def steps_for(n: int, quick: bool) -> int:
    return max(5, min(200, (100 if quick else 400) * 256**3 // (n**3) // 4))


class Way:
    """One way to multiply: a program, a number of threads, settings, and the cores it may use."""

    def __init__(self, name: str, command: list[str], env: dict[str, str], cores: str = "") -> None:
        self.name, self.env = name, {**os.environ, **env}
        self.command = (["taskset", "-c", cores] if cores else []) + command

    def run(self, n: int, steps: int) -> float:
        command = [c.replace("{n}", str(n)).replace("{steps}", str(steps)) for c in self.command]
        done = subprocess.run(command, env=self.env, capture_output=True, text=True, timeout=600)
        if done.returncode != 0:
            raise RuntimeError(f"{self.name}: {done.stderr[-500:]}")
        return statistics.median(float(x) for x in done.stdout.split())


def race(
    ways: list[Way], sizes: list[int], rounds: int, quick: bool
) -> dict[str, dict[int, list[float]]]:
    times: dict[str, dict[int, list[float]]] = {w.name: {n: [] for n in sizes} for w in ways}
    for _ in range(rounds):
        for n in sizes:
            for w in random.sample(ways, len(ways)):
                times[w.name][n].append(w.run(n, steps_for(n, quick)))
    return times


def table(times: dict[str, dict[int, list[float]]], sizes: list[int], peak: float) -> None:
    say(
        "| | "
        + " | ".join(f"{n}: ms | GFLOP/s" + (" | of the peak" if peak else "") for n in sizes)
        + " |"
    )
    say("| --- |" + " --- |" * (len(sizes) * (3 if peak else 2)))
    for name, rows in times.items():
        cells = []
        for n in sizes:
            t = statistics.median(rows[n])
            rate = 2 * n**3 / t / 1e6
            cells += [f"{t:.3g} ({min(rows[n]):.3g} to {max(rows[n]):.3g})", f"{rate:.0f}"]
            if peak:
                cells.append(f"{100 * rate / peak:.0f}%")
        say(f"| {name} | " + " | ".join(cells) + " |")
    say()


def siblings() -> tuple[str, int, int]:
    """One logical core of every physical one ("0,1"), how many those are, and all logical ones."""
    first: dict[tuple[str, str], int] = {}
    every = os.cpu_count() or 1
    for k in range(every):
        at = Path(f"/sys/devices/system/cpu/cpu{k}/topology")
        if not at.is_dir():
            return "", every, every
        key = ((at / "physical_package_id").read_text(), (at / "core_id").read_text())
        first.setdefault(key, k)
    return ",".join(map(str, sorted(first.values()))), len(first), every


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Why is a product of matrices slower than PyTorch's?"
    )
    parser.add_argument("--scepter", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--quick", action="store_true")
    args = parser.parse_args()
    args.scepter = str(Path(args.scepter).resolve())
    rounds = 2 if args.quick else 7
    started = time.time()

    say("## The machine\n")
    say("```text")
    if os.name != "nt":
        say(shell("lscpu | grep -v -E 'Vulnerab|Flags'"))
        say(
            "wide instructions: "
            + shell(
                "grep -m1 flags /proc/cpuinfo | tr ' ' '\\n' | grep -E '^(avx|fma|amx|f16c)' | tr '\\n' ' '"
            )
        )
        say(
            shell(
                "for c in /sys/devices/system/cpu/cpu0/cache/index*; do echo L$(cat $c/level) $(cat $c/type) $(cat $c/size), shared by cores $(cat $c/shared_cpu_list); done"
            )
        )
        say(shell("cat /proc/loadavg; grep -E '^cpu ' /proc/stat"))
    say(f"{shell(f'{args.scepter} --version')}, Python {sys.version.split()[0]}")
    say("```\n")
    one_each, physical, every = siblings()
    say(
        f"{physical} physical cores, {every} logical ones; one of each: {one_each or 'not known'}\n"
    )

    say("## What PyTorch uses\n")
    say("```text")
    say(
        shell(
            f'"{sys.executable}" -c "import torch; print(torch.__version__); print(torch.__config__.show()); print(torch.__config__.parallel_info())"'
        )
    )
    say("```\n")
    # MKL and oneDNN say which kernel ran, and with how many threads.
    say("```text")
    test = f"import torch; torch.set_num_threads({every}); a = torch.randn(512, 512); a @ a; a @ a"
    env = "" if os.name == "nt" else "MKL_VERBOSE=1 ONEDNN_VERBOSE=1 "
    say("\n".join(shell(f'{env}"{sys.executable}" -c "{test}"').splitlines()[:14]))
    say("```\n")

    with tempfile.TemporaryDirectory(prefix="matmul ") as d:
        source, torch_file = Path(d) / "matmul.scep", Path(d) / "torch_matmul.py"
        source.write_text("from std.string import find, split\n" + PROGRAM, encoding="utf-8")
        torch_file.write_text(TORCH, encoding="utf-8")
        exe = Path(d) / "matmul.exe"
        done = subprocess.run(
            [args.scepter, "build", "--release", str(source), "-o", str(exe)],
            capture_output=True,
            text=True,
        )
        if done.returncode != 0:
            raise SystemExit(done.stdout + done.stderr)

        def ours(threads: int, settings: str = "", tune: str = "off", cores: str = "") -> Way:
            name = f"Scepter, {threads} thr." + (f", {settings}" if settings else "")
            name += (", tuned" if tune != "off" else "") + (f", on cores {cores}" if cores else "")
            env = {"SCEPTER_THREADS": str(threads), "SCEPTER_TUNE": tune}
            if settings:
                env["SCEPTER_SETTINGS"] = settings
            return Way(name, [str(exe), "{n}", "{steps}"], env, cores)

        def theirs(threads: int, cores: str = "") -> Way:
            command = [sys.executable, str(torch_file), "{n}", "{steps}", str(threads)]
            return Way(
                f"PyTorch, {threads} thr." + (f", on cores {cores}" if cores else ""),
                command,
                {},
                cores,
            )

        say("## What Scepter chooses\n")
        say("```text")
        verbose = {**os.environ, "SCEPTER_VERBOSE": "1", "SCEPTER_TUNE": "off"}
        first = subprocess.run([str(exe), "256", "1"], env=verbose, capture_output=True, text=True)
        say(first.stderr.strip())
        tuned = Path(d) / "tune.json"
        say(
            shell(f'"{args.scepter}" tune')
            if os.name == "nt"
            else shell(f'SCEPTER_TUNE="{tuned}" "{args.scepter}" tune')
        )
        text = tuned.read_text() if tuned.is_file() else ""
        say(text)
        say("```\n")
        found = re.search(r'"peak": (\d+)', text)
        peak = float(found[1]) if found else 0.0

        sizes = [128, 256, 512, 1024] if args.quick else [64, 128, 256, 384, 512, 768, 1024, 2048]
        counts = sorted({1, physical, every})
        say("## 1. How many threads?\n")
        ways = [ours(t) for t in counts] + [theirs(t) for t in counts]
        if tuned.is_file():
            ways.append(ours(every, tune=str(tuned)))
        if one_each and physical < every:
            ways += [ours(physical, cores=one_each), theirs(physical, cores=one_each)]
        table(race(ways, sizes, rounds, args.quick), sizes, peak)

        # Two threads of one core share its first-level cache. Then a strip of the right matrix may only be half as deep.
        some = [256, 512, 1024]
        for t in sorted({physical, every}):
            say(f"## 2. How deep are the blocks? {t} threads\n")
            depths = [96, 128, 192, 256, 320, 384, 512]
            table(
                race(
                    [ours(t), *(ours(t, f"depth={k}") for k in depths)],
                    some,
                    max(2, rounds - 2),
                    args.quick,
                ),
                some,
                peak,
            )
            say(f"## 3. How large are the tasks? {t} threads\n")
            tasks = [
                (1, 96),
                (2, 48),
                (2, 96),
                (4, 48),
                (4, 96),
                (4, 192),
                (8, 96),
                (8, 192),
                (16, 512),
            ]
            table(
                race(
                    [ours(t), *(ours(t, f"rows={r},columns={c}") for r, c in tasks)],
                    some,
                    max(2, rounds - 2),
                    args.quick,
                ),
                some,
                peak,
            )
    say(f"{(time.time() - started) / 60:.0f} minutes")
    args.out.write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
