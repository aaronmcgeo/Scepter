"""Differential test of RUNNING programs: the compiled program against the Python interpreter.

Takes every program that passes the type checker (the examples, tests/conformance, and the corpus
harvested from the prototype's tests), runs it on both backends, and requires the same exit code,
the same stdout and the same stderr: so outputs, run-time errors and their messages must agree.
With `--fuzz N` it also mutates those programs (a character, a number, an operator) and compares
the ones that still type-check.

Usage: python tools/run_diff.py [--fuzz N] [--seed S] [--release] [-j JOBS] [files...]
Exit code 0 only if every comparison agrees.
"""

from __future__ import annotations

import argparse
import os
import random
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
PROTO_ENV = {**os.environ, "PYTHONIOENCODING": "utf-8", "PYTHONPATH": str(ROOT / "prototype")}
TIMEOUT = 30


# The prototype is frozen at v0.2: programs with tensors, `grad`, `with` or `?` follow spec v0.3,
# which only the compiler implements.
NEWER = re.compile(r"\bTensor\[|\bgrad\(|\bwith\b|\?")
TEXT = re.compile(r'#.*|"[^"\n]*"')


def newer(source: str) -> bool:
    return bool(NEWER.search(TEXT.sub("", source)))


def run(cmd: list[str], env: dict[str, str], cwd: Path) -> tuple[int, str, str]:
    try:
        p = subprocess.run(
            cmd,
            cwd=cwd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMEOUT,
            env=env,
        )
    except subprocess.TimeoutExpired:
        return -1, "", "timeout"
    return p.returncode, p.stdout.replace("\r\n", "\n"), p.stderr.replace("\r\n", "\n")


def compare(path: Path, cwd: Path, release: bool) -> tuple[str, list[str]]:
    """Returns ("skip"|"same"|"diff", problems)."""
    name = path.name
    if newer(path.read_text(encoding="utf-8")):
        return "skip", []
    # Only programs that type-check can run.
    code, _, _ = run([sys.executable, "-m", "scepter_proto", "check", name], PROTO_ENV, cwd)
    if code != 0:
        return "skip", []
    want = run([sys.executable, "-m", "scepter_proto", "run", name], PROTO_ENV, cwd)
    if want[0] == -1:
        return "skip", []  # an infinite loop in the interpreter: nothing to compare
    cmd = [str(EXE), "run", name, *(["--release"] if release else [])]
    got = run(cmd, dict(os.environ), cwd)
    problems = []
    if want != got:
        problems.append(f"{name}: prototype exit {want[0]}, native exit {got[0]}")
        for label, a, b in zip(("stdout", "stderr"), want[1:], got[1:], strict=True):
            if a != b:
                problems.append(f"  {label} differs:\n--- prototype\n{a}\n--- native\n{b}")
    return ("diff" if problems else "same"), problems


NUMBER = re.compile(r"\b\d+\b")
OPERATORS = ["+", "-", "*", "//", "%", "<", "<=", ">", ">=", "==", "!="]


def mutate(text: str, rng: random.Random) -> str:
    """A small change that usually keeps the program well-formed: change a number or an operator."""
    kind = rng.choice(["number", "number", "operator", "swap"])
    if kind == "number":
        matches = list(NUMBER.finditer(text))
        if matches:
            m = rng.choice(matches)
            new = rng.choice(["0", "1", "2", "7", "255", "256", "1000", "9223372036854775807"])
            return text[: m.start()] + new + text[m.end() :]
    if kind == "operator":
        for _ in range(8):
            op = rng.choice(OPERATORS)
            positions = [m.start() for m in re.finditer(re.escape(f" {op} "), text)]
            if positions:
                i = rng.choice(positions)
                new = rng.choice(OPERATORS)
                return text[: i + 1] + new + text[i + 1 + len(op) :]
    lines = text.split("\n")
    if len(lines) > 2:
        i = rng.randrange(len(lines))
        j = rng.randrange(len(lines))
        lines[i], lines[j] = lines[j], lines[i]
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fuzz", type=int, default=0)
    ap.add_argument("--seed", type=int, default=2026)
    ap.add_argument("--release", action="store_true")
    ap.add_argument("-j", "--jobs", type=int, default=4)
    ap.add_argument("files", nargs="*")
    args = ap.parse_args()
    if not EXE.exists():
        print(f"error: build the compiler first (missing {EXE})", file=sys.stderr)
        return 2

    files = [Path(f) for f in args.files] or sorted(
        [
            *(ROOT / "examples").glob("*.scep"),
            *(ROOT / "tests" / "conformance").glob("*.scep"),
            *(ROOT / "tests" / "corpus").glob("*.scep"),
        ]
    )
    rng = random.Random(args.seed)
    sources = [(p.name, p.read_text(encoding="utf-8")) for p in files]

    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        jobs: list[Path] = []
        for name, text in sources:
            p = tmp / name
            p.write_text(text.replace("\r\n", "\n"), encoding="utf-8", newline="\n")
            jobs.append(p)
        for n in range(args.fuzz):
            name, text = rng.choice(sources)
            mutated = mutate(mutate(text, rng), rng) if rng.random() < 0.3 else mutate(text, rng)
            p = tmp / f"fuzz_{n}.scep"
            p.write_text(mutated.replace("\r\n", "\n"), encoding="utf-8", newline="\n")
            jobs.append(p)
        with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
            results = list(pool.map(lambda p: compare(p, tmp, args.release), jobs))

    counts = {"same": 0, "diff": 0, "skip": 0}
    problems: list[str] = []
    for status, probs in results:
        counts[status] += 1
        problems += probs
    for p in problems[:40]:
        print(p)
    print(
        f"run_diff: {counts['same']} identical, {counts['diff']} different, "
        f"{counts['skip']} skipped (type errors or timeouts)"
    )
    return 1 if counts["diff"] else 0


if __name__ == "__main__":
    sys.exit(main())
