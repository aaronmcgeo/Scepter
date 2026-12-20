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


def check(args: list[str]) -> None:
    fmt_check(args)
    lint(args)
    test(args)
    print("check: all passed")


def lox(args: list[str]) -> None:
    run(py(), str(ROOT / "tools" / "lox_test.py"), *args)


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
    "check": (check, "fmt-check, lint, test (run before every commit)"),
    "lox": (lox, "run the Lox suite, e.g. lox --upto 8 (also --only NN, -v)"),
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
