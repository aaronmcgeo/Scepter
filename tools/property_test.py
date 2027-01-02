"""Tests of `scepter test` (docs/testing.md), and the property tests of Scepter itself.

1. tests/properties/failing.scep: tests that fail on purpose. The case that is shown has to be the
   smallest one, `--replay` has to give it again, and everything has to be the same every time.
2. tests/properties/stopping.scep: a test that never ends and one that crashes fail alone.
3. The other programs in tests/properties: they have to pass, in debug and release builds.
4. The formatter: formatted twice is formatted once, for programs that were changed at random.

Usage: python tools/property_test.py [--cases N] [--quick]
"""

from __future__ import annotations

import argparse
import os
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from scep_test import BUILT, EXE, ROOT

TESTS = ROOT / "tests" / "properties"
# What must be shown for the tests in failing.scep: the arguments, and how it failed.
SMALLEST = {
    "small_numbers": (["x = 1000"], "it is False"),
    "negative_numbers": (["x = -57"], "it is False"),
    "short_lists": (["xs = [0, 0, 0, 0]"], "it is False"),
    "no_index_out_of_range": (["xs = [0]", "i = 1"], "error[E0502]"),
    "sums": (["xs = [100]"], "it is False"),
    "texts": (['s = "aaa"'], "it is False"),
    "equal_ones": (["xs = [6, 6]"], "it is False"),
    "rich": (['a = Account(name="", cents=777)'], "it is False"),
    "flat": (["s = Shape.Many([Shape.Many([Shape.Dot])])"], "it is False"),
    "tensors": (None, "it is False"),
    "tables": (['d = {"": Some(-1)}'], "it is False"),
    "printing": (["x = 3"], "it is False"),
    "trees": (["e = Expr.Neg(Expr.Neg(Expr.Num(0)))"], "it is False"),
    "blanks": (['s = "\\n"'], "it is False"),
    "long_lists": (["xs = [" + ", ".join(["False"] * 70) + "]"], "it is False"),
    "first_error": (["n = 0"], "error[E0501]"),
    "runaway": (["n = 0"], "error[E0504]"),
    "second_one": (
        [
            "xs = []",
            'ys = [Account(name="", cents=10), Account(name="", cents=100)]',
        ],
        "it is False",
    ),
}


def scepter(*args: str, text: str | None = None) -> tuple[int, str]:
    env = {**os.environ, "SCEPTER_CACHE": os.environ.get("SCEPTER_CACHE", str(BUILT / "cache"))}
    done = subprocess.run(
        [str(EXE), *args],
        cwd=ROOT,
        env=env,
        input=(text or "").encode(),
        capture_output=True,
        timeout=600,
    )
    return done.returncode, (done.stdout + done.stderr).decode("utf-8", "replace")


def failures(said: str) -> dict[str, list[str]]:
    """The lines below each `FAIL  name`."""
    out: dict[str, list[str]] = {}
    name = ""
    for line in said.splitlines():
        if m := re.match(r"FAIL  (\w+), in case \d+ of \d+", line):
            name = m.group(1)
            out[name] = []
        elif line.startswith("  ") and name:
            out[name].append(line.strip())
        elif not line.startswith("x is"):
            name = ""
    return out


def check_failing(options: list[str]) -> list[str]:
    file = "tests/properties/failing.scep"
    problems = []
    code, said = scepter("test", file, *options)
    if code != 1:
        return [f"exit code {code}, wanted 1\n{said}"]
    # With other cases it becomes as small.
    for seed in ("2", "5", "9"):
        other = failures(scepter("test", file, *options, "--only", "second_one", "--seed", seed)[1])
        shown = other.get("second_one", [])[:2]
        if shown != SMALLEST["second_one"][0]:
            problems.append(f"second_one with the seed {seed}: shown {shown}")
    if (code, said) != scepter("test", file, *options):
        problems.append("the second run was different")
    found = failures(said)
    if "ok    fine (5 cases)" not in said:
        problems.append(f"`fine` did not pass with 5 cases\n{said}")
    if f"\n1 passed, {len(SMALLEST)} failed" not in said:
        problems.append(f"the last line is wrong: {said.splitlines()[-1]}")
    for name, (args, how) in SMALLEST.items():
        lines = found.get(name)
        if lines is None:
            problems.append(f"{name} did not fail")
            continue
        shown = lines[: len(args or [])]
        if args is not None and shown != args:
            problems.append(f"{name}: shown {shown}, wanted {args}")
        if not any(how in x for x in lines):
            problems.append(f"{name}: no {how!r} in {lines}")
        # The line that is shown is the command that gives the case again.
        line = next((x for x in lines if x.startswith("again: scepter ")), "")
        token = line.split(" ")[-1]
        code, again = scepter(*line.removeprefix("again: scepter ").split(" "))
        if code != 1 or not all(x in again for x in shown) or how not in again:
            problems.append(f"{name}: --replay {token} gave {code}\n{again}")
    code, said = scepter("test", file, *options, "--replay", "fine:0")
    if code != 0 or "it does not fail now" not in said:
        problems.append(f"a case that does not fail: {code}\n{said}")
    code, said = scepter("test", file, *options, "--replay", "fine:?")
    if code != 1 or "is no token" not in said:
        problems.append(f"a token that is none: {code}\n{said}")
    code, said = scepter("test", file, *options, "--only", "fine", "--cases", "7")
    if code != 0 or "fine (7 cases)" not in said or "1 passed, 0 failed" not in said:
        problems.append(f"--only: {code}\n{said}")
    code, said = scepter("test", file, *options, "--only", "nothing_like_this")
    if code != 1 or "no test has this name" not in said:
        problems.append(f"--only with nothing: {code}\n{said}")
    return problems


def check_stopping(options: list[str]) -> list[str]:
    """A test that never ends, and one that ends the program, fail alone: the others still run."""
    file = "tests/properties/stopping.scep"
    code, said = scepter("test", file, *options, "--timeout", "1")
    lines = said.splitlines()
    wanted = [
        "ok    before (100 cases)",
        "FAIL  endless: a case takes longer than 1 s (`--timeout`)",
        "ok    between (100 cases)",
        "FAIL  crash: a case has ended the program",
        "ok    after (100 cases)",
        "3 passed, 2 failed",
    ]
    problems = []
    if code != 1 or [x for x in lines if x in wanted] != wanted:
        problems.append(f"stopping.scep: {code}\n{said}")
    line = next((x for x in lines if "again: scepter " in x), "")
    args = line.strip().removeprefix("again: scepter ").split(" ")
    code, again = scepter(*args, "--timeout", "1")
    if code != 1 or "  xs = [" not in again or "endless: a case takes longer" not in again:
        problems.append(f"{line}: {code}\n{again}")
    return problems


def check_usage() -> list[str]:
    problems = []
    for args, wanted in (
        (("test", "examples/01_hello.scep"), "there are no tests in"),
        (("test", "tests/properties/failing.scep", "--cases", "x"), "needs a whole number"),
        (("run", "tests/properties/failing.scep", "--seed", "1"), "belong to `test`"),
        (("test", "tests/properties/failing.scep", "--timeout", "x"), "a number of seconds"),
        (("run", "tests/properties/failing.scep"), "there are only tests"),
    ):
        code, said = scepter(*args)
        if code == 0 or wanted not in said:
            problems.append(f"{args}: {code}, {said}")
    # A program that ends itself before the first test has not passed.
    with tempfile.TemporaryDirectory(prefix="scepter test ") as d:
        path = Path(d) / "early.scep"
        path.write_text(EARLY, encoding="utf-8")
        for options in ([], ["--release"]):
            code, said = scepter("test", str(path), *options)
            if code != 1 or "done" not in said or "before the first test" not in said:
                problems.append(f"exit before the tests: {code}, {said}")
    return problems


EARLY = """from std.env import exit


@property_test
def bad(n: i64) -> bool:
    return False


print("done")
exit(0)
"""


# ---- the formatter ----


def scrambled(text: str, rng: random.Random) -> str:
    """The same program, written badly: other blanks, other blank lines, comments."""
    out = []
    for line in text.splitlines():
        body = line.lstrip(" ")
        depth = len(line) - len(body)
        if '"' not in line and "#" not in line and body:
            body = re.sub(r" ([=+*/<>-]+) ", lambda m: f"{'  ' * rng.randint(0, 1)}{m[0]}", body)
            body = re.sub(r", ", lambda _: "," + " " * rng.randint(0, 3), body)
            if rng.random() < 0.1:
                body += " " * rng.randint(0, 3) + "#a note"
        out.append(" " * depth + body + " " * rng.randint(0, 2))
        if rng.random() < 0.1:
            out += [""] * rng.randint(1, 4)
    return "\n".join(out) + "\n"


def check_formatter(count: int) -> list[str]:
    rng = random.Random(2026)
    files = sorted((ROOT / "examples").glob("*.scep")) + sorted((ROOT / "stdlib").rglob("*.scep"))
    problems = []
    with tempfile.TemporaryDirectory(prefix="scepter fmt ") as d:
        for i in range(count):
            file = rng.choice(files)
            path = Path(d) / f"{i}.scep"
            path.write_text(scrambled(file.read_text("utf-8"), rng), encoding="utf-8")
        for _ in range(2):
            code, said = scepter("fmt", d)
            if code != 0:
                return [f"{code}: {said}"]
        if f"0 of {count} files changed" not in said:
            problems.append(f"formatting twice is not formatting once: {said}")
    return problems


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--cases", type=int, default=0, help="cases for each test, instead of its own")
    ap.add_argument("--quick", action="store_true", help="only debug builds")
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    more = ["--cases", str(args.cases)] if args.cases else []
    builds = [[]] if args.quick else [[], ["--release"]]
    results = [("usage", check_usage()), ("the formatter", check_formatter(60))]
    for options in builds:
        how = " ".join(options) or "debug"
        results.append((f"failing.scep ({how})", check_failing(options)))
        results.append((f"stopping.scep ({how})", check_stopping(options)))
        for path in sorted(TESTS.glob("*.scep")):
            if path.name in ("failing.scep", "stopping.scep"):
                continue
            code, said = scepter("test", path.relative_to(ROOT).as_posix(), *options, *more)
            bad = [] if code == 0 and "memory leak" not in said else [f"exit code {code}\n{said}"]
            results.append((f"{path.name} ({how})", bad))
    for name, problems in results:
        print(f"{'FAIL' if problems else 'PASS'}  {name}")
        for p in problems:
            print("      " + p.replace("\n", "\n      "))
    failed = sum(1 for _, p in results if p)
    print(f"\n{len(results) - failed} passed, {failed} failed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
