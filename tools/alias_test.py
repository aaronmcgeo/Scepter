"""The aliasing exit criterion of Phase 3: a loop that vectorizes only because Scepter proved that
its lists do not overlap (docs/memory-model.md, "Aliasing").

The loop below writes two lists and reads ten. LLVM can check at run time that a few pointers do not
overlap, but it gives up when that takes too many comparisons, so without a proof this loop stays
scalar. The test compiles the generated IR twice, as it is and with the alias metadata removed, and
requires vector arithmetic on doubles in the first and none in the second. It also checks that the C
back end passes `restrict` pointers only to loops behind a guard.

Usage: python tools/alias_test.py        (the LLVM half needs clang; the C half runs anywhere)
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
READS = "abcdefghjk"
PARAMS = ", ".join(f"{c}: list[f64]" for c in [*READS, "out", "alt"])
PROGRAM = f"""def mix({PARAMS}):
    for i in range(len(out)):
        out[i] = {" + ".join(f"{c}[i]" for c in READS)}
        alt[i] = {" - ".join(f"{c}[i]" for c in READS)}

def ones(n: i64, v: f64) -> list[f64]:
    xs: list[f64] = []
    for i in range(n):
        xs.append(v)
    return xs

def main():
    out = ones(100, 0.0)
    alt = ones(100, 0.0)
    mix({", ".join(f"ones(100, {i + 1}.0)" for i in range(len(READS)))}, out, alt)
    print(out[99], alt[99])
"""


def scepter(*args: str) -> str:
    p = subprocess.run([str(EXE), *args], capture_output=True, text=True, encoding="utf-8")
    if p.returncode != 0:
        sys.exit(f"alias_test: scepter {' '.join(args)} failed:\n{p.stderr}")
    return p.stdout


def vector_ops(ir: str, tmp: Path) -> int:
    """How many vector additions of doubles clang makes of the function `mix`."""
    src, out = tmp / "m.ll", tmp / "m.out.ll"
    src.write_text(ir, encoding="utf-8")
    subprocess.run(
        ["clang", "-O3", "-S", "-emit-llvm", "-Wno-override-module", str(src), "-o", str(out)],
        check=True,
        capture_output=True,
    )
    body = out.read_text(encoding="utf-8").split("@sct_f_mix(", 1)[1].split("\n}", 1)[0]
    return len(re.findall(r"fadd <\d+ x double>", body))


def main() -> int:
    # The LLVM half needs clang to be the compiler `scepter` itself picks, not just a clang on PATH
    # (the Windows CI runner has both clang and SCEPTER_CC=gcc). The C half works with any compiler.
    chosen = os.environ.get("SCEPTER_CC", "")
    with_llvm = shutil.which("clang") is not None and (not chosen or "clang" in chosen)
    ok = True
    with tempfile.TemporaryDirectory() as t:
        tmp = Path(t)
        prog = tmp / "mix.scep"
        prog.write_text(PROGRAM, encoding="utf-8", newline="\n")
        if with_llvm:
            ir = scepter("emit-llvm", str(prog), "--release")
            plain = re.sub(r", !(?:alias\.scope|noalias) !\d+", "", ir)
            proved, unproved = vector_ops(ir, tmp), vector_ops(plain, tmp)
            print(f"alias_test: vector additions with the proof {proved}, without it {unproved}")
            ok = proved > 0 and unproved == 0
        else:
            print(
                f"alias_test: only the C back end ({chosen or 'no clang'}: no LLVM back end here)"
            )
        c = scepter("emit-c", str(prog), "--release")
    kernels = re.findall(r"^static inline int (\w+)\(.*restrict", c, re.M)
    # Every kernel is entered only from its loop's header, which only the guard jumps to.
    ok &= bool(kernels) and c.count("restrict") == sum(
        line.count("restrict") for line in c.splitlines() if line.startswith("static inline int ")
    )
    if not ok:
        print("alias_test: FAILED")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
