"""The libraries for linking Windows programs with zig, built beforehand.

    python tools/link_set.py FOLDER [--zig zig.exe]

The first program that `zig cc` links for Windows takes a minute, because zig compiles the
libraries of MinGW-w64 then. This lets it do that once and copies what it gives its linker: the
start of a program (crt2.obj) and that of a module for Python (dllcrt2.obj), the import libraries of
the C library, zig's own additions to it and its compiler runtime. The archives of a release contain
the folder; the compiler links with it (compiler/scepter-driver/src/toolchain.rs). It works on every
system, because zig compiles for all of them.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

# Everything that the runtime of Scepter uses from Windows.
PROGRAM = """#include <math.h>
#include <stdio.h>
#include <windows.h>
int main(int c, char **v) { (void)v; return printf("%g", sin((double)c)) > 0 ? 0 : 1; }
"""
NEEDED = ("crt2.obj", "dllcrt2.obj", "libmingw32.lib", "compiler_rt.lib", "kernel32.lib")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("folder", type=Path)
    ap.add_argument("--zig", default="zig")
    args = ap.parse_args()
    with tempfile.TemporaryDirectory() as t:
        source, exe = Path(t, "a.c"), Path(t, "a.exe")
        source.write_text(PROGRAM, encoding="utf-8")
        env = os.environ | {"ZIG_VERBOSE_LINK": "1", "ZIG_GLOBAL_CACHE_DIR": str(Path(t, "zig"))}
        cmd = [args.zig, "cc", "-target", "x86_64-windows-gnu", "-O2", "-fno-sanitize=undefined"]
        files, link = {}, ""
        for more in ([], ["-shared"]):
            out = [*more, "-lm", "-o", str(exe.with_suffix(".dll") if more else exe)]
            r = subprocess.run([*cmd, str(source), *out], env=env, capture_output=True)
            said = r.stderr.decode("utf-8", errors="replace")
            if r.returncode != 0:
                raise SystemExit(said[-3000:])
            link = next((x for x in said.splitlines() if x.lstrip().startswith("lld-link")), "")
            found = re.findall(r"zig[\\/]o[\\/](\w+)[\\/]([\w.-]+\.(?:lib|obj))", link)
            files |= {name: Path(t, "zig", "o", folder, name) for folder, name in found}
        files.pop("a.obj", None)
        if missing := [n for n in NEEDED if n not in files]:
            raise SystemExit(f"zig did not say where these are: {missing}\n{link[:3000]}")
        shutil.rmtree(args.folder, ignore_errors=True)
        args.folder.mkdir(parents=True)
        for name, path in sorted(files.items()):
            shutil.copyfile(path, args.folder / name)
    size = sum(p.stat().st_size for p in args.folder.iterdir())
    print(f"{len(files)} files, {size / 1e6:.1f} MB in {args.folder}")


if __name__ == "__main__":
    main()
