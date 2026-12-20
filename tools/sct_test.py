"""Golden-output test runner for the Scepter prototype (modelled on tools/lox_test.py).

Finds examples/NN_*.sct, runs `python -m scepter_proto run <file>` on each (from the repo root,
10 second timeout) and checks the result against comments in the file:

  # expect: <text>                      the next line of stdout must be <text>
  # expect error[E0xxx]                 stderr must contain that error code; exit code 65
  # expect runtime error[E05xx]         stderr must contain that error code; exit code 70

Otherwise the exit code must be 0 and stdout must be exactly the `# expect:` lines.

Usage: python tools/sct_test.py [--only NN] [-v]
Exits 0 only if every selected test passes (and also when there are no examples yet).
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
EXAMPLES_DIR = ROOT / "examples"
TIMEOUT_S = 10

EXPECT_OUTPUT = re.compile(r"#\s*expect: ?(.*)")
EXPECT_RUNTIME_ERROR = re.compile(r"#\s*expect runtime error\[(E\d{4})\]")
EXPECT_COMPILE_ERROR = re.compile(r"#\s*expect error\[(E\d{4})\]")
FILE_NUMBER = re.compile(r"(\d+)_")


@dataclass
class Expectations:
    output: list[str] = field(default_factory=list)
    compile_errors: list[str] = field(default_factory=list)
    runtime_errors: list[str] = field(default_factory=list)

    @property
    def exit_code(self) -> int:
        if self.compile_errors:
            return 65
        if self.runtime_errors:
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
        if m := EXPECT_RUNTIME_ERROR.search(line):
            exp.runtime_errors.append(m.group(1))
        elif m := EXPECT_COMPILE_ERROR.search(line):
            exp.compile_errors.append(m.group(1))
        elif m := EXPECT_OUTPUT.search(line):
            exp.output.append(m.group(1))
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
    # Relative, forward-slash path, so messages read `examples/01_hello.sct:3:5` everywhere.
    rel = path.relative_to(ROOT).as_posix()
    env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
    try:
        proc = subprocess.run(
            [sys.executable, "-m", "scepter_proto", "run", rel],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMEOUT_S,
            env=env,
        )
    except subprocess.TimeoutExpired:
        return Result([f"timed out after {TIMEOUT_S}s (infinite loop?)"])

    problems = []
    actual_output = proc.stdout.splitlines()
    if actual_output != exp.output:
        problems.append(describe_output_mismatch(exp.output, actual_output))

    for code in exp.compile_errors + exp.runtime_errors:
        if f"error[{code}]" not in proc.stderr:
            problems.append(f"missing error[{code}] on stderr")

    if proc.returncode != exp.exit_code:
        last = proc.stderr.strip().splitlines()[-1] if proc.stderr.strip() else "(stderr empty)"
        problems.append(f"exit code {proc.returncode}, expected {exp.exit_code}; stderr: {last}")

    return Result(problems, proc.stdout, proc.stderr)


def find_tests(only: int | None) -> list[Path]:
    tests = []
    for path in sorted(EXAMPLES_DIR.glob("*.sct")):
        m = FILE_NUMBER.match(path.name)
        if only is not None and not (m and int(m.group(1)) == only):
            continue
        tests.append(path)
    return tests


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run the Scepter example programs.")
    parser.add_argument("--only", type=int, metavar="NN", help="only example number NN")
    parser.add_argument("-v", "--verbose", action="store_true", help="show output of failures")
    args = parser.parse_args(argv)

    tests = find_tests(args.only)
    if not tests:
        print("No examples selected. They are drafted milestone by milestone with /example.")
        return 0

    failed = 0
    for path in tests:
        result = run_test(path)
        if not result.problems:
            print(f"PASS  {path.name}")
            continue
        failed += 1
        print(f"FAIL  {path.name}")
        for problem in result.problems:
            print(f"      {problem}")
        if args.verbose:
            print("      --- stdout ---")
            print("\n".join(f"      {line}" for line in result.stdout.splitlines()))
            print("      --- stderr ---")
            print("\n".join(f"      {line}" for line in result.stderr.splitlines()))

    print(f"\n{len(tests) - failed} passed, {failed} failed, {len(tests)} total")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
