"""What does `--overflow-checks` cost?

Builds bench/phase6/overflow.scep three times and runs the programs in turns.

    wraps      --release
    checks     --release --overflow-checks
    branches   the same, with a check behind every operation (SCEPTER_OVERFLOW=plain): what it would
               cost without the pass for loops

Nothing else may run meanwhile, and the laptop has to be on mains power.
Windows moves programs between fast and slow cores as it likes, so give it one: `--core 0` is a fast
one on an i3-1215U, `--core 4` a slow one.
Usage: python bench/phase6/overflow.py [--rounds N] [--core N] [--write FILE]
"""

from __future__ import annotations

import argparse
import os
import random
import statistics
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAME = "scepter.exe" if os.name == "nt" else "scepter"
WAYS: list[tuple[str, list[str], dict[str, str]]] = [
    ("wraps", ["--release"], {}),
    ("checks", ["--release", "--overflow-checks"], {}),
    ("branches", ["--release", "--overflow-checks"], {"SCEPTER_OVERFLOW": "plain"}),
]


def stay_on(core: int) -> None:
    """This process and those that it starts."""
    if os.name == "nt":
        import ctypes

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.GetCurrentProcess.restype = ctypes.c_void_p
        kernel.SetProcessAffinityMask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        if not kernel.SetProcessAffinityMask(kernel.GetCurrentProcess(), 1 << core):
            raise ctypes.WinError(ctypes.get_last_error())
    else:
        os.sched_setaffinity(0, {core})


def main() -> None:
    parser = argparse.ArgumentParser(description="What --overflow-checks costs.")
    parser.add_argument("--rounds", type=int, default=9)
    parser.add_argument("--write", help="also write the table into this file")
    parser.add_argument("--core", type=int, help="run on this logical core")
    args = parser.parse_args()
    if args.core is not None:
        stay_on(args.core)
    exe = ROOT / "target" / "debug" / NAME  # how fast the compiler is does not matter here
    times: dict[str, dict[str, list[tuple[float, float]]]] = {}
    checks: dict[str, set[str]] = {}
    with tempfile.TemporaryDirectory(prefix="scepter bench ", ignore_cleanup_errors=True) as d:
        built = {}
        for way, options, settings in WAYS:
            out = Path(d) / f"{way}.exe"
            source = str(ROOT / "bench" / "phase6" / "overflow.scep")
            subprocess.run(
                [str(exe), "build", source, "-o", str(out), *options],
                check=True,
                env={**os.environ, **settings},
            )
            built[way] = out
        for _ in range(args.rounds):
            for way in random.sample(list(built), len(built)):
                done = subprocess.run([str(built[way])], capture_output=True, text=True, check=True)
                for line in done.stdout.splitlines():
                    name, check, fastest, median = line.split()
                    checks.setdefault(name, set()).add(check)
                    row = times.setdefault(name, {}).setdefault(way, [])
                    row.append((float(fastest), float(median)))
    lines = [
        "| Loop | wraps, µs | `--overflow-checks`, µs | Ratio "
        "| a check behind every operation, µs | Ratio |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for name, ways in times.items():
        assert len(checks[name]) == 1, f"{name}: different results {checks[name]}"
        middle = {w: statistics.median(m for _, m in ways[w]) for w in ways}
        span = {
            w: f"({min(m for _, m in ways[w]):.0f} to {max(m for _, m in ways[w]):.0f})"
            for w in ways
        }
        base = middle["wraps"]
        cells = [f"{base:.0f} {span['wraps']}"]
        for w in ("checks", "branches"):
            cells += [f"{middle[w]:.0f} {span[w]}", f"{middle[w] / base:.2f}"]
        lines.append(f"| {name} | {' | '.join(cells)} |")
    text = "\n".join(lines)
    print(text)
    if args.write:
        Path(args.write).write_text(text + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
