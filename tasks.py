"""Cross-platform task runner for Scepter (replaces make). Standard library only.

Usage: python tasks.py <task> [args]    (python tasks.py help lists the tasks)
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parent
VENV = ROOT / ".venv"
VENV_PY = VENV / ("Scripts/python.exe" if os.name == "nt" else "bin/python")


def py() -> str:
    """The venv's Python if it exists; otherwise this Python (CI installs tools globally)."""
    return str(VENV_PY) if VENV_PY.exists() else sys.executable


def run(*cmd: str, ok: tuple[int, ...] = (0,)) -> None:
    """Print a command, run it from the repo root, and exit on failure.

    Arguments are passed as a list (no shell), so paths with spaces are safe.
    """
    print(f"$ {subprocess.list2cmdline(cmd)}", flush=True)
    try:
        code = subprocess.run(cmd, cwd=ROOT).returncode
    except FileNotFoundError:
        print(f"error: command not found: {cmd[0]}", file=sys.stderr)
        sys.exit(127)
    if code not in ok:
        print(f"error: command failed with exit code {code}", file=sys.stderr)
        sys.exit(code)


def setup(_: list[str]) -> None:
    if not VENV_PY.exists():
        # On Windows the default `python` may be newer; the project targets 3.12.
        base = ["py", "-3.12"] if os.name == "nt" and shutil.which("py") else [sys.executable]
        run(*base, "-m", "venv", str(VENV))
    run(str(VENV_PY), "-m", "pip", "install", "--upgrade", "pip")
    run(str(VENV_PY), "-m", "pip", "install", "-r", str(ROOT / "requirements-dev.txt"))
    # PyTorch is the reference for tensors, gradients and Orb; the CPU build is enough.
    index = "https://download.pytorch.org/whl/cpu"
    run(str(VENV_PY), "-m", "pip", "install", "torch", "--index-url", index)


def test(_: list[str]) -> None:
    # pytest exit code 5 means "no tests collected": fine before any exercise exists.
    run(py(), "-m", "pytest", ok=(0, 5))
    run("cargo", "test", "--workspace")


def lint(_: list[str]) -> None:
    run(py(), "-m", "ruff", "check", ".")
    run("cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings")


def fmt(_: list[str]) -> None:
    run(py(), "-m", "ruff", "format", ".")
    run("cargo", "fmt", "--all")


def fmt_check(_: list[str]) -> None:
    run(py(), "-m", "ruff", "format", "--check", ".")
    run("cargo", "fmt", "--all", "--check")


def proto_test(_: list[str]) -> None:
    run(py(), "-m", "pytest", "prototype/tests")


def orb_test(args: list[str]) -> None:
    """Tensors, `grad` and Orb against PyTorch, on both back ends, with and without fusion.
    --quick: only the default build."""
    modes = [[]] if "--quick" in args else [[], ["--release"], ["--no-fuse"], ["--backend", "c"]]
    run("cargo", "build", "-p", "scepter-driver")
    for mode in modes:
        for script in ("ops.py", "nn.py"):
            run(py(), str(ROOT / "tests" / "orb_vs_torch" / script), *mode)


def check(args: list[str]) -> None:
    """Everything that must pass before a commit. --quick: skip the slow comparisons (the prototype
    and both back ends on every program, and all but one mode against PyTorch)."""
    fmt_check(args)
    lint(args)
    test(args)
    if "--quick" in args:
        run("cargo", "build", "-p", "scepter-driver")
        run(py(), str(ROOT / "tools" / "sct_test.py"), "--backend", "native")
        orb_test(args)
        print("check --quick: all passed")
        return
    orb_test(args)
    proto_test(args)
    examples([])  # all 20 examples pass since the type checker (M5)
    conformance([])  # the Rust compiler against the prototype (Phase 2)
    print("check: all passed")


COMPILER_CRATES = [
    "scepter-syntax",
    "scepter-sema",
    "scepter-ir",
    "scepter-vizier",
    "scepter-codegen-c",
    "scepter-driver",
]


def compiler_test(_: list[str]) -> None:
    """Unit and snapshot tests of the Stage 0 compiler crates only (faster than `test`)."""
    run("cargo", "test", *[a for crate in COMPILER_CRATES for a in ("-p", crate)])


def conformance(args: list[str]) -> None:
    """Build `scepter`, then make it agree with the Python prototype on everything.

    1. the front end: tokens, AST and type-checker output of every program and 150 mutated ones;
    2. examples/ and tests/{conformance,modules,memory}/ on both backends: same stdout, stderr
       and exit code;
    3. the same programs compiled with --release (debug-only error cases skipped);
    4. every runnable program of the prototype's own tests (tests/corpus) on both backends;
    5. RC fuzzing (see `memory`);
    6. with clang: the C and the LLVM back end each on every program.
    Pass --full to also fuzz running programs (several minutes)."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "frontend_diff.py"), "--fuzz", "150")
    run(py(), str(ROOT / "tools" / "sct_test.py"), "--backend", "both")
    run(py(), str(ROOT / "tools" / "sct_test.py"), "--backend", "native", "--release")
    fuzz = ["--fuzz", "300"] if "--full" in args else []
    run(py(), str(ROOT / "tools" / "run_diff.py"), *fuzz)
    memory(args)
    # 6. the LLVM back end (needs clang): the same programs again with it, and with --full the
    #    byte-for-byte comparison of the two back ends (tools/backend_diff.py, also run by CI).
    chosen = os.environ.get("SCEPTER_CC", "")  # the compiler scepter will use, if forced
    if shutil.which("clang") and (not chosen or "clang" in chosen):
        for backend in ("c", "llvm"):
            os.environ["SCEPTER_BACKEND"] = backend
            run(py(), str(ROOT / "tools" / "sct_test.py"), "--backend", "native")
        os.environ.pop("SCEPTER_BACKEND", None)
        if "--full" in args:
            run(py(), str(ROOT / "tools" / "backend_diff.py"))
    else:
        print("conformance: no clang, so the LLVM back end is not tested here")


def memory(args: list[str]) -> None:
    """RC fuzzing: random programs that share and mutate heap values must be leak-free (the debug
    leak tracker) and match the prototype. tests/memory/ runs with the other programs above.
    100 programs by default; --full runs 300 (as CI does)."""
    count = "300" if "--full" in args else "100"
    run(py(), str(ROOT / "tools" / "rc_fuzz.py"), "--count", count)
    run(py(), str(ROOT / "tools" / "loop_fuzz.py"), "--count", count)
    run(py(), str(ROOT / "tools" / "alias_test.py"))


def bench(args: list[str]) -> None:
    run(py(), str(ROOT / "bench" / "run_bench.py"), *args)


def bench_phase4(args: list[str]) -> None:
    run(py(), str(ROOT / "bench" / "phase4" / "run.py"), *args)


def lox(args: list[str]) -> None:
    run(py(), str(ROOT / "tools" / "lox_test.py"), *args)


def examples(args: list[str]) -> None:
    run(py(), str(ROOT / "tools" / "sct_test.py"), *args)


def sct(args: list[str]) -> None:
    if len(args) != 1:
        print('usage: python tasks.py sct "<file.sct>"', file=sys.stderr)
        sys.exit(2)
    # The prototype is not installed; point Python at it for the child process.
    os.environ["PYTHONPATH"] = str(ROOT / "prototype")
    run(py(), "-m", "scepter_proto", "run", args[0], ok=(0, 65, 70))


def help_(_: list[str]) -> None:
    print(__doc__)
    for name, (_fn, desc) in TASKS.items():
        print(f"  {name:<10} {desc}")


TASKS: dict[str, tuple[Callable[[list[str]], None], str]] = {
    "setup": (setup, "create .venv (Python 3.12) and install requirements-dev.txt"),
    "test": (test, "pytest, then cargo test --workspace"),
    "lint": (lint, "ruff check, then cargo clippy -D warnings"),
    "fmt": (fmt, "ruff format, then cargo fmt"),
    "fmt-check": (fmt_check, "check formatting without changing files"),
    "proto-test": (proto_test, "pytest on prototype/tests"),
    "check": (
        check,
        "everything, before every commit (--quick: without the slow comparisons)",
    ),
    "orb-test": (orb_test, "tensors, grad and Orb against PyTorch (--quick: one mode)"),
    "compiler-test": (compiler_test, "cargo test on the compiler crates only"),
    "conformance": (
        conformance,
        "the Rust compiler against the prototype (front end now; more per milestone)",
    ),
    "memory": (memory, "RC fuzzing: random programs must be leak-free and match the prototype"),
    "bench": (bench, "build and time the benchmarks (bench/run_bench.py); writes bench/RESULTS.md"),
    "bench-phase4": (bench_phase4, "Orb against PyTorch; writes bench/RESULTS-phase4.md"),
    "lox": (lox, "run the Lox suite, e.g. lox --upto 8 (also --only NN, -v)"),
    "examples": (examples, "run examples/*.sct against their # expect lines (--only NN, -v)"),
    "sct": (sct, 'run one Scepter file, e.g. sct "examples/01_hello.sct"'),
    "help": (help_, "list the tasks"),
}


def main() -> None:
    name = sys.argv[1] if len(sys.argv) > 1 else "help"
    if name not in TASKS:
        print(f"unknown task: {name}\n", file=sys.stderr)
        help_([])
        sys.exit(2)
    TASKS[name][0](sys.argv[2:])


if __name__ == "__main__":
    main()
