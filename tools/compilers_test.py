"""Real programs with every C compiler that Scepter supports, built as a user builds them.

    python tools/compilers_test.py [--exe SCEPTER] [--need clang,gcc,...] [--cc NAME=PATH ...]

Without --cc it takes all that it finds: `clang` and `gcc` on PATH, `zig` (the one that Scepter
fetches), and on Windows the clang of LLVM with the headers and libraries of Visual Studio, as
`llvm-clang` and `clang-cl`. --need: these have to be there, and it is an error when one is missing.
--exe: another Scepter than the one in target/debug, for example an installed one.

"As a user": warnings of the C compiler are not errors (SCEPTER_WERROR is not set), and to prove it
one program is built with a compiler that warns about nearly everything. It also looks which
compiler was really used: Scepter takes another one when somebody has none that works, and then
nothing would be tested. The release checklist (docs/release/checklist.md) asks for this before
every tag.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from scep_test import (  # noqa: E402
    DEBUG_ONLY_ERRORS,
    Run,
    check_expectations,
    normalize,
    parse_expectations,
)

WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
LLVM = Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "LLVM" / "bin"
# Texts, numbers, errors, files, threads, tensors, training, devices: what a program needs of the C
# library and of the system.
PROGRAMS = """
    examples/01_hello.scep examples/14_optional_result.scep examples/19_particles.scep
    tests/conformance/30_convert_float_to_int.scep tests/par/01_squares.scep
    tests/native/04_tensors.scep tests/native/07_training_memory.scep tests/native/11_packed.scep
    tests/native/13_json.scep tests/native/27_files.scep tests/native/36_topology.scep
""".split()
OWN = """# Numbers that need more than 64 bits on their way, and a program that chooses a device.
import orb

big = 1e19
print(i64(-2.5), u64(big), i64(9.2e18))
x = (orb.zeros(2, 3) + 1.0).to(orb.device("cpu"))
print(x.sum().item())
# expect: -2 10000000000000000000 9200000000000000000
# expect: 6.0
"""
WAYS = {
    "debug": [],
    "release": ["--release"],
    "portable": ["--release", "--portable"],
    "C back end": ["--backend", "c"],
}
LLVM_WAYS = {
    "LLVM back end": ["--backend", "llvm"],
    "LLVM back end, release": ["--backend", "llvm", "--release"],
}
MODULE = """
@export
def twice(xs: list[f64]) -> list[f64]:
    out: list[f64] = []
    for x in xs:
        out.append(2.0 * x)
    return out


@export
def third(xs: list[i64]) -> i64:
    return xs[2]
"""
USE = """
import twice_
print(twice_.twice([1.5, 2]), twice_.third([1, 2, 3]))
for _ in range(3):
    try:
        twice_.third([1])
    except IndexError as e:
        print("an error came back")
"""


def scepter(exe: Path, *args: object, cc: str, cwd: Path = ROOT, **more: str) -> Run:
    env = {k: v for k, v in os.environ.items() if k not in ("SCEPTER_WERROR", "SCEPTER_BACKEND")}
    env |= {"SCEPTER_CC": cc, **more}
    command = [str(exe), *map(str, args)]
    r = subprocess.run(command, cwd=cwd, env=env, capture_output=True)
    out, err = (normalize(s.decode("utf-8", "replace")) for s in (r.stdout, r.stderr))
    return Run(r.returncode, out, err)


def zig(exe: Path) -> str | None:
    """The one that Scepter fetches, which it does now if it is not there."""
    said = scepter(exe, "toolchain", "install", cc="")
    found = re.findall(r"\S.*?zig(?:\.exe)?(?=\s|$)", said.stdout + said.stderr, re.MULTILINE)
    paths = [w for line in found for w in re.findall(r"(?:[A-Za-z]:)?[\\/].*", line)]
    return next((p for p in paths if Path(p).is_file()), None)


def compilers(exe: Path) -> dict[str, str]:
    found = {name: shutil.which(name) for name in ("clang", "gcc")}
    if sys.platform == "darwin":
        del found["gcc"]  # it is clang with another name
    found["zig"] = zig(exe)
    if WINDOWS:
        for name, program in (("llvm-clang", "clang"), ("clang-cl", "clang-cl")):
            path = LLVM / f"{program}.exe"
            found[name] = str(path) if path.is_file() else None
        if found["llvm-clang"] and found["clang"] == found["llvm-clang"]:
            del found["clang"]
    return {name: path for name, path in found.items() if path}


def used(exe: Path, cc: str) -> str:
    """What `scepter run --verbose` says about the compiler, and the system it builds for."""
    r = scepter(exe, "run", "--verbose", "examples/01_hello.scep", cc=cc)
    line = re.search(r"C compiler: (.*)", r.stderr)
    return line[1] if line else f"nobody knows: {r}"


def machine(cc: str) -> str:
    way = ["cc"] if Path(cc).stem == "zig" else []
    if Path(cc).stem == "clang-cl":
        way = ["--driver-mode=gcc"]
    r = subprocess.run([cc, *way, "-dumpmachine"], capture_output=True, text=True)
    return r.stdout.strip()


def programs(exe: Path, cc: str, way: str, options: list[str], work: Path) -> tuple[int, list[str]]:
    """How many programs were really built and run, and what was wrong."""
    own = work / "own.scep"
    own.write_text(OWN, encoding="utf-8")
    problems, count = [], 0
    for file in [*(ROOT / name for name in PROGRAMS), own]:
        want = parse_expectations(file.read_text(encoding="utf-8"))
        if "--release" in options and DEBUG_ONLY_ERRORS & set(want.runtime_errors):
            continue
        count += 1
        run = scepter(exe, "run", *options, file, cc=cc)
        wrong = check_expectations(way, run, want)
        problems += [f"{file.name}: {w}" for w in wrong]
        if wrong:
            problems += [f"  | {line}" for line in run.stderr.splitlines()[:12]]
    return count, problems


def loud(exe: Path, cc: str) -> list[str]:
    """A compiler that warns about everything. The next version of any compiler has new warnings,
    and a user can do nothing about them."""
    # The last one fits to nearly every function of the runtime, with every compiler and system.
    flags = "-Wall -Wextra -Wconversion -Wdeclaration-after-statement"
    run = scepter(exe, "run", "examples/19_particles.scep", cc=cc, SCEPTER_CFLAGS=flags)
    problems = [] if run.code == 0 else [f"a warning stopped the build: {run.stderr[:600]}"]
    # And in our own tests they do stop it: otherwise this would prove nothing.
    run = scepter(
        exe, "run", "examples/19_particles.scep", cc=cc, SCEPTER_CFLAGS=flags, SCEPTER_WERROR="1"
    )
    if run.code == 0:
        problems.append("with SCEPTER_WERROR=1 a warning was no error")
    return problems


def module(exe: Path, cc: str, work: Path) -> list[str]:
    """A module for Python, used by this Python, also with an error that goes back to it."""
    (work / "twice_.scep").write_text(MODULE, encoding="utf-8")
    built = scepter(exe, "build", "--python-module", "twice_", "twice_.scep", cc=cc, cwd=work)
    if built.code != 0:
        return [f"a module for Python: {built.stderr[:600]}"]
    r = subprocess.run([sys.executable, "-c", USE], cwd=work, capture_output=True, text=True)
    want = ["[3.0, 4.0] 3", *["an error came back"] * 3]
    return [] if r.stdout.splitlines() == want else [f"a module for Python: {r}"]


def property_tests(exe: Path, cc: str) -> list[str]:
    run = scepter(exe, "test", "tests/properties/language.scep", cc=cc)
    return [] if run.code == 0 else [f"scepter test: {run.stdout[-300:]}{run.stderr[:600]}"]


def no_wish(exe: Path) -> list[str]:
    """Without SCEPTER_CC, as most people have it: Scepter chooses, and it has to work."""
    run = scepter(exe, "run", "--verbose", "examples/19_particles.scep", cc="")
    found = re.search(r"C compiler: (.*)", run.stderr)
    print(f"without a wish: {found[1] if found else '?'}", flush=True)
    return [] if run.code == 0 and found else [f"without SCEPTER_CC: {run.stderr[:600]}"]


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--exe", type=Path, default=ROOT / "target" / "debug" / f"scepter{EXE}")
    ap.add_argument("--need", default="", help="names that have to be there")
    ap.add_argument("--cc", action="append", default=[], metavar="NAME=PATH")
    ap.add_argument("--path", metavar="NAME", help="only say where this one is, for SCEPTER_CC")
    args = ap.parse_args()
    exe = args.exe.resolve()
    if args.path:
        print(compilers(exe)[args.path])
        return
    exe = exe if exe.is_file() else exe.with_name(exe.name + EXE)
    chosen = dict(one.split("=", 1) for one in args.cc)
    need = [n for n in args.need.split(",") if n]
    if not chosen:
        chosen = compilers(exe)
        known = ["clang", "gcc", "zig", *(["llvm-clang", "clang-cl"] if WINDOWS else [])]
        for name in known:
            if name not in chosen and name not in need:
                print(f"{name}: not on this computer, NOT TESTED", flush=True)
        need = need or ["zig"]  # Scepter fetches it, so it is always there
        problems = [f"{name} is not there" for name in need if name not in chosen]
        if args.need:
            chosen = {name: path for name, path in chosen.items() if name in need}
    else:
        problems = [f"{name} is not there" for name in need if name not in chosen]
    for name, cc in chosen.items():
        target = machine(cc)
        print(f"{name}: {cc}, for {target}", flush=True)
        mine = []
        if name in ("llvm-clang", "clang-cl") and "msvc" not in target:
            mine.append(f"it builds for {target}, not with the libraries of Microsoft")
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
            work = Path(t)
            os.environ["SCEPTER_CACHE"] = str(work / "cache")
            said = used(exe, cc)
            if Path(cc).name.lower() not in said.lower():
                mine.append(f"another compiler was used: {said}")
            for way, options in (WAYS | (LLVM_WAYS if "clang" in name else {})).items():
                count, wrong = programs(exe, cc, way, options, work)
                mine += wrong
                print(f"  {'FAIL' if wrong else 'ok  '} {count} programs, {way}", flush=True)
            for what, wrong in (
                ("a compiler with new warnings", loud(exe, cc)),
                ("a module for Python", module(exe, cc, work)),
                ("property tests", property_tests(exe, cc)),
            ):
                mine += wrong
                print(f"  {'FAIL' if wrong else 'ok  '} {what}", flush=True)
        problems += [f"{name}: {p}" for p in mine]
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        os.environ["SCEPTER_CACHE"] = str(Path(t) / "cache")
        problems += no_wish(exe)
    if not chosen:
        problems.append("no compiler was tested")
    if problems:
        raise SystemExit("\n".join(problems))
    print(f"compilers_test: all passed ({', '.join(chosen)})")


if __name__ == "__main__":
    main()
