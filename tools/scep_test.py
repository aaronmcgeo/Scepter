"""Golden-output test runner for Scepter programs (modelled on tools/lox_test.py).

Finds NN_*.scep programs in examples/ and tests/conformance/ and runs each one through a backend:

  proto    the Python prototype:      python -m scepter_proto run <file>
  native   the Rust compiler:         target/debug/scepter run <file>     (generates C, calls cc)
  both     runs both, and requires the two to behave IDENTICALLY: same exit code, same stdout,
           same stderr (so the diagnostics and the run-time error messages must match too)

The expectations are comments in the program:

  # expect: <text>                      the next line of stdout must be <text>
  # expect error[E0xxx]                 stderr must contain that error code; exit code 65
  # expect runtime error[E05xx]         stderr must contain that error code; exit code 70

Otherwise the exit code must be 0 and stdout must be exactly the `# expect:` lines.

Usage: python tools/scep_test.py [--backend proto|native|both] [--release] [--only NN] [--dir DIR]
                                [--through NN] [-v]
Exits 0 only if every selected test passes (and also when there are no programs).
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# What is built here stays here, not in the cache of the user. Some programs also write files
# into it.
BUILT = ROOT / "target" / "scepter"
BUILT.mkdir(parents=True, exist_ok=True)
os.environ.setdefault("SCEPTER_CACHE", str(BUILT / "cache"))
DEFAULT_DIRS = [
    ROOT / "examples",
    ROOT / "tests" / "conformance",
    ROOT / "tests" / "modules",
    ROOT / "tests" / "memory",
    ROOT / "tests" / "stdlib",
    ROOT / "tests" / "par",
]
# Features newer than the prototype (frozen at v0.2): only the compiler runs these programs.
NATIVE_DIRS = [ROOT / "tests" / "native", ROOT / "examples" / "start"]
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
TIMEOUT_S = {"proto": 30, "native": 180}

EXPECT_OUTPUT = re.compile(r"#\s*expect: ?(.*)")
EXPECT_RUNTIME_ERROR = re.compile(r"#\s*expect runtime error\[(E\d{4})\]")
EXPECT_COMPILE_ERROR = re.compile(r"#\s*expect error\[(E\d{4})\]")
FILE_NUMBER = re.compile(r"(\d+)_")
STDIN_LINE = re.compile(r"#\s*stdin: ?(.*)")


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
class Run:
    """What one backend did with one program."""

    code: int
    stdout: str
    stderr: str


# Release builds wrap on integer overflow (E0503) and do not count call depth (E0504); see
# docs/decisions.md. Programs that expect those two errors only make sense in debug builds.
DEBUG_ONLY_ERRORS = {"E0503", "E0504"}
OVERFLOW_CHECKS = False  # --overflow-checks


@dataclass
class Result:
    problems: list[str]
    runs: dict[str, Run] = field(default_factory=dict)
    skipped: str = ""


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


def normalize(text: str) -> str:
    return text.replace("\r\n", "\n")


def run_backend(backend: str, path: Path, release: bool, profile: tuple[str, ...] = ()) -> Run:
    """Run `path` with one backend. The file is given relative to the repo root, with forward
    slashes, so messages read `examples/01_hello.scep:3:5` on every platform."""
    rel = path.relative_to(ROOT).as_posix()
    if backend == "proto":
        env = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
        cmd = [sys.executable, "-m", "scepter_proto", "run", rel]
    else:
        env = {**os.environ}
        checks = ["--overflow-checks"] if OVERFLOW_CHECKS else []
        cmd = [str(EXE), "run", rel, *(["--release", *checks] if release else []), *profile]
    # `# stdin: text` lines are the program's standard input (none: an empty input, never the
    # terminal, so a program that reads cannot hang the test run).
    text = path.read_text(encoding="utf-8")
    lines = [m.group(1) for m in map(STDIN_LINE.search, text.splitlines()) if m]
    stdin_text = "".join(line + "\n" for line in lines)
    proc = subprocess.Popen(
        cmd,
        cwd=ROOT,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
    )
    try:
        out, err = proc.communicate(input=stdin_text, timeout=TIMEOUT_S[backend])
    except subprocess.TimeoutExpired:
        kill_tree(proc)
        proc.communicate()
        return Run(-1, "", f"timed out after {TIMEOUT_S[backend]}s (infinite loop?)")
    return Run(proc.returncode, normalize(out), normalize(err))


def kill_tree(proc: subprocess.Popen) -> None:
    """Kill a process and its children: `scepter run` starts the compiled program as a child, and
    killing only the parent would leave that program running."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
    else:
        proc.kill()


def check_expectations(name: str, run: Run, exp: Expectations) -> list[str]:
    problems = []
    if run.code == -1:
        return [f"{name}: {run.stderr}"]
    actual_output = run.stdout.splitlines()
    if actual_output != exp.output:
        problems.append(f"{name}: {describe_output_mismatch(exp.output, actual_output)}")
    for code in exp.compile_errors + exp.runtime_errors:
        if f"error[{code}]" not in run.stderr:
            problems.append(f"{name}: missing error[{code}] on stderr")
    if run.code != exp.exit_code:
        last = run.stderr.strip().splitlines()[-1] if run.stderr.strip() else "(stderr empty)"
        problems.append(f"{name}: exit code {run.code}, expected {exp.exit_code}; stderr: {last}")
    return problems


def run_test(path: Path, backend: str, release: bool, profile: bool = False) -> Result:
    exp = parse_expectations(path.read_text(encoding="utf-8"))
    debug_only = DEBUG_ONLY_ERRORS - ({"E0503"} if OVERFLOW_CHECKS else set())
    if release and backend != "proto" and debug_only & set(exp.runtime_errors):
        return Result([], skipped="debug builds only")
    native_only = path.parent in NATIVE_DIRS
    backends = ["proto", "native"] if backend == "both" and not native_only else [backend]
    if native_only:
        backends = ["native"]
    result = Result([])
    if profile:
        # Counting changes nothing but the speed, and neither does using the counts.
        with tempfile.TemporaryDirectory(prefix="scepter profile ") as d:
            file = Path(d) / "counts"
            for what in ("--profile", "--use-profile"):
                run = run_backend("native", path, release, (what, "--profile-file", str(file)))
                result.runs[what] = run
                result.problems += check_expectations(what, run, exp)
                if not file.is_file() and not exp.compile_errors:
                    result.problems.append("the program wrote no profile")
                if not file.is_file():
                    break
        return result
    for b in backends:
        run = run_backend(b, path, release)
        result.runs[b] = run
        result.problems += check_expectations(b, run, exp)
    if backend == "both" and len(result.runs) == 2:
        p, n = result.runs["proto"], result.runs["native"]
        if p.code != n.code:
            result.problems.append(
                f"backends differ: exit code {p.code} (proto) vs {n.code} (native)"
            )
        if p.stdout != n.stdout:
            result.problems.append("backends differ: stdout")
        if p.stderr != n.stderr:
            result.problems.append("backends differ: stderr")
    return result


def find_tests(dirs: list[Path], only: int | None, through: int | None) -> list[Path]:
    tests = []
    for d in dirs:
        for path in sorted(d.glob("*.scep")):
            m = FILE_NUMBER.match(path.name)
            if only is not None and not (m and int(m.group(1)) == only):
                continue
            if (
                through is not None
                and d == ROOT / "examples"
                and not (m and int(m.group(1)) <= through)
            ):
                continue
            tests.append(path)
    return tests


def show(result: Result) -> None:
    for backend, run in result.runs.items():
        print(f"      --- {backend}: exit {run.code} ---")
        print("\n".join(f"      | {line}" for line in run.stdout.splitlines()))
        if run.stderr.strip():
            print("      --- stderr ---")
            print("\n".join(f"      | {line}" for line in run.stderr.splitlines()))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the Scepter example and conformance programs."
    )
    parser.add_argument("--backend", choices=["proto", "native", "both"], default="proto")
    parser.add_argument("--release", action="store_true", help="native: compile with --release")
    parser.add_argument(
        "--overflow-checks", action="store_true", help="with --release: E0503 stays on"
    )
    parser.add_argument(
        "--profile", action="store_true", help="native: with counters, and then with the counts"
    )
    parser.add_argument("--only", type=int, metavar="NN", help="only program number NN")
    parser.add_argument("--through", type=int, metavar="NN", help="only examples 1 to NN")
    parser.add_argument("--dir", action="append", type=Path, help="a directory of programs")
    parser.add_argument("-j", "--jobs", type=int, default=4)
    parser.add_argument("-v", "--verbose", action="store_true", help="show output of failures")
    args = parser.parse_args(argv)
    global OVERFLOW_CHECKS
    OVERFLOW_CHECKS = args.overflow_checks

    if args.backend != "proto" and not EXE.exists():
        print(f"error: build the compiler first (missing {EXE})", file=sys.stderr)
        return 2
    dirs = [d if d.is_absolute() else ROOT / d for d in args.dir or []]
    if not dirs:
        dirs = [*DEFAULT_DIRS, *(NATIVE_DIRS if args.backend != "proto" else [])]
    tests = find_tests(dirs, args.only, args.through)
    if not tests:
        print("No programs selected.")
        return 0

    with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        results = list(
            pool.map(lambda p: run_test(p, args.backend, args.release, args.profile), tests)
        )

    failed = 0
    for path, result in zip(tests, results, strict=True):
        label = f"{path.parent.name}/{path.name}" if path.parent.name != "examples" else path.name
        if result.skipped:
            print(f"SKIP  {label} ({result.skipped})")
            continue
        if not result.problems:
            print(f"PASS  {label}")
            continue
        failed += 1
        print(f"FAIL  {label}")
        for problem in result.problems:
            print(f"      {problem}")
        if args.verbose:
            show(result)

    skipped = sum(1 for r in results if r.skipped)
    passed = len(tests) - failed - skipped
    summary = f"{passed} passed, {failed} failed, {skipped} skipped, {len(tests)} total"
    print(f"\n{summary} ({args.backend})")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
