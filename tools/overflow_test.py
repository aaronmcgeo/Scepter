"""`--release --overflow-checks`: numbers that do not fit are found, and loops give the same.

tests/overflow/loops.scep has many kinds of loops. It is built without `--release`, where a check
stands behind every operation, and with `--release --overflow-checks`, where loops check many
numbers at once (compiler/scepter-vizier/src/overflow.rs). Then both get the same random numbers:
small ones, ones whose products do not fit, and a few that are much too large, at any place. What
they print, the error, and its line and column have to be the same.

Usage: python tools/overflow_test.py [--cases N] [--seed N] [--quick] [--keep DIR]
"""

from __future__ import annotations

import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from scep_test import BUILT, EXE, ROOT

PROGRAM = "tests/overflow/loops.scep"
SOURCE = (ROOT / PROGRAM).read_text(encoding="utf-8")
LOOPS = len(re.findall(r"^        case \d+:", SOURCE, re.MULTILINE))
# Around the ends of vectors, and of the pieces that loops run in (2,048 and 65,536)
LENGTHS = [0, 1, 2, 3, 5, 8, 17, 64, 100, 1000, 2047, 2048, 2049, 4100, 65535, 65536, 65537, 70001]


def build(folder: Path, name: str, options: list[str], settings: dict[str, str]) -> Path:
    out = folder / (name + (".exe" if os.name == "nt" else ""))
    env = {**os.environ, **settings}
    env.setdefault("SCEPTER_CACHE", str(BUILT / "cache"))
    command = [str(EXE), "build", PROGRAM, "-o", str(out), *options]
    done = subprocess.run(command, cwd=ROOT, env=env, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{name}: could not be built\n{done.stdout}{done.stderr}")
    return out


def run(exe: Path, case: list[str]) -> tuple[int, str, str]:
    done = subprocess.run([str(exe), *case], capture_output=True, text=True, timeout=120)
    return done.returncode, done.stdout, done.stderr


def ways(quick: bool) -> list[tuple[str, list[str], dict[str, str]]]:
    checked = ["--release", "--overflow-checks"]
    chosen = os.environ.get("SCEPTER_CC", "")
    clang = shutil.which("clang") is not None and (not chosen or "clang" in chosen)
    found = [("llvm", checked, {"SCEPTER_BACKEND": "llvm"})] if clang else []
    if quick and found:
        return found
    return [*found, ("c", checked, {"SCEPTER_BACKEND": "c"})]


def wraps(folder: Path) -> str:
    """Without the flag, a release build wraps: otherwise this test would prove nothing."""
    exe = build(folder, "wraps", ["--release"], {})
    code, out, err = run(exe, ["18", "100", "1", "3"])
    return "" if code == 0 and out and not err else f"exit code {code}, {out!r}, {err!r}"


def replays(folder: Path) -> str:
    """A test that fails because of the flag needs it again."""
    file = folder / "even.scep"
    test = "@property_test\ndef even(x: i64) -> bool:\n    return x * 4 % 2 == 0\n"
    file.write_text(test, encoding="utf-8")
    command = [str(EXE), "test", str(file), "--release", "--overflow-checks"]
    env = {**os.environ}
    env.setdefault("SCEPTER_CACHE", str(BUILT / "cache"))
    out = subprocess.run(command, capture_output=True, text=True, env=env).stdout
    again = [line for line in out.splitlines() if "again:" in line]
    good = "E0503" in out and len(again) == 1 and "--release --overflow-checks" in again[0]
    return "" if good else out


def main() -> int:
    parser = argparse.ArgumentParser(description="Tests of --overflow-checks.")
    parser.add_argument("--cases", type=int, default=2000)
    parser.add_argument("--seed", type=int, default=random.randrange(10**6))
    parser.add_argument("--quick", action="store_true", help="one back end, fewer cases")
    parser.add_argument("--keep", help="build into this folder and leave the programs there")
    args = parser.parse_args()
    rng = random.Random(args.seed)
    count = 400 if args.quick else args.cases
    print(f"seed {args.seed}")

    cases: list[list[str]] = []
    for loop in range(LOOPS):
        cases += [[str(loop), str(n), "1", str(size)] for n in (0, 1, 3000) for size in range(5)]
    while len(cases) < count:
        n = rng.choice(LENGTHS) if rng.random() < 0.6 else rng.randrange(6000)
        size = rng.choice([0, 0, 1, 1, 1, 2, 2, 3, 4, 4])
        cases.append([str(rng.randrange(LOOPS)), str(n), str(rng.randrange(10**6)), str(size)])

    failed = 0
    with tempfile.TemporaryDirectory(prefix="scepter overflow ", ignore_cleanup_errors=True) as d:
        folder = Path(args.keep or d)
        problem = wraps(folder)
        print(f"{'FAIL' if problem else 'PASS'}  a release build without the flag wraps {problem}")
        failed += bool(problem)
        problem = replays(folder)
        print(f"{'FAIL' if problem else 'PASS'}  `scepter test` says how to run it again {problem}")
        failed += bool(problem)
        exact = build(folder, "exact", [], {})
        with ThreadPoolExecutor(max_workers=2) as pool:
            wanted = list(pool.map(lambda c: run(exact, c), cases))
            errors = sum(w[0] == 70 for w in wanted)
            seen = {c[0] for c, w in zip(cases, wanted, strict=True) if w[0] == 70}
            print(f"{len(cases)} cases, {errors} of them with an error, in {len(seen)} loops")
            if not len(cases) / 10 < errors < len(cases) * 9 / 10:
                print("FAIL  nearly all cases end in the same way: they test nothing")
                failed += 1
            for name, options, settings in ways(args.quick):
                exe = build(folder, name, options, settings)
                bad = 0
                for case, want, got in zip(
                    cases, wanted, pool.map(lambda c, e=exe: run(e, c), cases), strict=True
                ):
                    if got == want:
                        continue
                    bad += 1
                    if bad <= 5:
                        print(f"FAIL  {name}: {' '.join(case)}\n  wanted {want}\n  got    {got}")
                print(
                    f"{'FAIL' if bad else 'PASS'}  {name}: {len(cases) - bad} the same, {bad} not"
                )
                failed += bool(bad)
    print("overflow_test:", f"{failed} failed" if failed else "all passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
