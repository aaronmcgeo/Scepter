"""Differential test of the two code generators: every program must give byte-identical stdout,
stderr and exit code when compiled by the C back end and by the LLVM back end (P3-M6).

Runs examples/ and tests/{conformance,modules,memory,stdlib}/ in debug and release builds. Needs
clang (the LLVM back end compiles its IR with it).

Usage: python tools/backend_diff.py [--release-only] [-j 6]
"""

from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
DIRS = [
    "examples",
    "tests/conformance",
    "tests/modules",
    "tests/memory",
    "tests/stdlib",
    "tests/par",
    "tests/native",
]
STDIN_LINE = re.compile(r"#\s*stdin: ?(.*)")
# Programs that expect an overflow or a stack overflow describe the debug build (release builds
# wrap, and a runaway recursion may become an endless loop): skipped in release, like scep_test.py.
DEBUG_ONLY = re.compile(r"#\s*expect runtime error\[(E0503|E0504)\]")
TIMEOUT_S = 120


def run(path: Path, backend: str, release: bool) -> tuple[int, str, str]:
    rel = path.relative_to(ROOT).as_posix()
    text = path.read_text(encoding="utf-8")
    stdin = "".join(m.group(1) + "\n" for m in map(STDIN_LINE.search, text.splitlines()) if m)
    cmd = [str(EXE), "run", rel, "--backend", backend, *(["--release"] if release else [])]
    proc = subprocess.Popen(
        cmd,
        cwd=ROOT,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    try:
        out, err = proc.communicate(input=stdin, timeout=TIMEOUT_S)
    except subprocess.TimeoutExpired:
        # `scepter run` starts the program as a child: kill the whole tree, not just scepter.
        if os.name == "nt":
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
        else:
            proc.kill()
        proc.communicate()
        return -1, "", f"timed out after {TIMEOUT_S}s"
    return proc.returncode, out.replace("\r\n", "\n"), err.replace("\r\n", "\n")


def compare(path: Path, release: bool) -> str | None:
    if release and DEBUG_ONLY.search(path.read_text(encoding="utf-8")):
        return None
    c = run(path, "c", release)
    llvm = run(path, "llvm", release)
    if c == llvm:
        return None
    mode = "release" if release else "debug"
    what = [n for n, a, b in zip(("exit code", "stdout", "stderr"), c, llvm, strict=True) if a != b]
    detail = (c[2].strip().splitlines()[:2], llvm[2].strip().splitlines()[:2])
    return f"{path.relative_to(ROOT).as_posix()} ({mode}): {', '.join(what)} differ {detail}"


def main() -> int:
    ap = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    ap.add_argument("--release-only", action="store_true")
    ap.add_argument("-j", "--jobs", type=int, default=os.cpu_count() or 4)
    args = ap.parse_args()
    programs = sorted(p for d in DIRS for p in (ROOT / d).glob("*.scep"))
    modes = [True] if args.release_only else [False, True]
    jobs = [(p, m) for m in modes for p in programs]
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(lambda j: compare(*j), jobs))
    bad = [r for r in results if r]
    for r in bad:
        print(r, flush=True)
    same = len(jobs) - len(bad)
    print(f"backend_diff: {same}/{len(jobs)} runs identical on the C and LLVM back ends")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
