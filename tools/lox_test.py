"""Test runner for pylox (Crafting Interpreters part 2, in Python).

Finds learning/lox/tests/chNN_*/**/*.lox, runs `<this python> -m pylox <file>` on each one
(from learning/lox, 5 second timeout), and checks the result against comments in the file:

  // expect: <text>                   the next line of stdout must be <text>
  // expect runtime error: <message>  stderr must contain <message> as a line; exit code 70
  // [line N] Error...                stderr must contain that line; exit code 65

Otherwise the exit code must be 0. Exit codes follow the book (sysexits.h).

Usage: python tools/lox_test.py [--upto N] [--only NN] [-v]
Exits 0 only if every selected test passes.
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOX_DIR = ROOT / "learning" / "lox"
TESTS_DIR = LOX_DIR / "tests"
TIMEOUT_S = 5

EXPECT_OUTPUT = re.compile(r"// expect: ?(.*)")
EXPECT_RUNTIME_ERROR = re.compile(r"// expect runtime error: (.+)")
EXPECT_SYNTAX_ERROR = re.compile(r"// (\[line \d+\] Error.*)")
CHAPTER_DIR = re.compile(r"ch(\d+)_")


@dataclass
class Expectations:
    output: list[str] = field(default_factory=list)
    runtime_error: str | None = None
    syntax_errors: list[str] = field(default_factory=list)

    @property
    def exit_code(self) -> int:
        if self.syntax_errors:
            return 65
        if self.runtime_error:
            return 70
        return 0


@dataclass
class Result:
    problems: list[str]
    stdout: str = ""
    stderr: str = ""


def parse_expectations(source: str) -> Expectations:
    exp = Expectations()
    for line in source.splitlines():
        if m := EXPECT_OUTPUT.search(line):
            exp.output.append(m.group(1))
        elif m := EXPECT_RUNTIME_ERROR.search(line):
            exp.runtime_error = m.group(1)
        elif m := EXPECT_SYNTAX_ERROR.search(line):
            exp.syntax_errors.append(m.group(1))
    return exp


def describe_output_mismatch(expected: list[str], actual: list[str]) -> str:
    for i, (e, a) in enumerate(zip(expected, actual, strict=False), start=1):
        if e != a:
            return f"output line {i}: expected {e!r}, got {a!r}"
    if len(actual) < len(expected):
        return f"missing output line {len(actual) + 1}: expected {expected[len(actual)]!r}"
    return f"extra output line {len(expected) + 1}: {actual[len(expected)]!r}"


def run_test(path: Path) -> Result:
    exp = parse_expectations(path.read_text(encoding="utf-8"))
    try:
        proc = subprocess.run(
            [sys.executable, "-m", "pylox", str(path)],
            cwd=LOX_DIR,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMEOUT_S,
            env={**os.environ, "PYTHONIOENCODING": "utf-8"},
        )
    except subprocess.TimeoutExpired:
        return Result([f"timed out after {TIMEOUT_S}s (infinite loop?)"])

    problems = []
    actual_output = proc.stdout.splitlines()
    if actual_output != exp.output:
        problems.append(describe_output_mismatch(exp.output, actual_output))

    error_lines = [line.strip() for line in proc.stderr.splitlines()]
    for expected_error in exp.syntax_errors:
        if expected_error not in error_lines:
            problems.append(f"missing error on stderr: {expected_error}")
    if exp.runtime_error and exp.runtime_error not in error_lines:
        problems.append(f"missing runtime error on stderr: {exp.runtime_error}")

    if proc.returncode != exp.exit_code:
        last = error_lines[-1] if error_lines else "(stderr empty)"
        problems.append(f"exit code {proc.returncode}, expected {exp.exit_code}; stderr: {last}")

    return Result(problems, proc.stdout, proc.stderr)


def find_tests(upto: int | None, only: int | None) -> list[Path]:
    tests: list[Path] = []
    for chapter_dir in sorted(TESTS_DIR.glob("ch*_*")):
        m = CHAPTER_DIR.match(chapter_dir.name)
        if not chapter_dir.is_dir() or not m:
            continue
        chapter = int(m.group(1))
        if (only is not None and chapter != only) or (upto is not None and chapter > upto):
            continue
        tests.extend(sorted(chapter_dir.rglob("*.lox")))
    return tests


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run the pylox test suite.")
    parser.add_argument("--upto", type=int, metavar="N", help="chapters up to and including N")
    parser.add_argument("--only", type=int, metavar="NN", help="only chapter NN")
    parser.add_argument("-v", "--verbose", action="store_true", help="show output of failures")
    args = parser.parse_args(argv)

    tests = find_tests(args.upto, args.only)
    if not tests:
        print("No Lox tests selected. Automated tests start at chapter 8.")
        return 0

    failed = 0
    for path in tests:
        name = path.relative_to(TESTS_DIR).as_posix()
        result = run_test(path)
        if not result.problems:
            print(f"PASS  {name}")
            continue
        failed += 1
        print(f"FAIL  {name}")
        for problem in result.problems:
            print(f"      {problem}")
        if args.verbose:
            print("      --- stdout ---")
            print("\n".join(f"      {line}" for line in result.stdout.splitlines()))
            print("      --- stderr ---")
            print("\n".join(f"      {line}" for line in result.stderr.splitlines()))

    passed = len(tests) - failed
    print(f"\n{passed} passed, {failed} failed, {len(tests)} total")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
