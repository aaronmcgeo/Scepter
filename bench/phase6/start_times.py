"""How long it takes until a program runs: the first time, and every time after that.

    python bench/phase6/start_times.py [--runs 15] [--out FILE]

- `scepter run examples/01_hello.scep` with an empty cache (nothing was ever built: the runtime is
  compiled too), after a change in the program, and again without a change; Python and its hello for
  comparison.
- How long `scepter build` takes for every program in examples/, new each time, with the runtime in
  the cache. The C compiler is the one that Scepter finds (`scepter doctor`).

Leave the computer alone while it runs, on mains power. Uses target/release/scepter.
"""

from __future__ import annotations

import argparse
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SUFFIX = ".exe" if os.name == "nt" else ""
EXE = ROOT / "target" / "release" / f"scepter{SUFFIX}"
HELLO = ROOT / "examples" / "01_hello.scep"
sys.path.insert(0, str(ROOT / "bench" / "phase4"))
from ab import alone  # noqa: E402


def timed(cmd: list[object], cache: Path) -> float:
    env = {k: v for k, v in os.environ.items() if not k.startswith("SCEPTER_")}
    env["SCEPTER_CACHE"] = str(cache)
    start = time.perf_counter()
    r = subprocess.run([str(c) for c in cmd], env=env, cwd=cache.parent, capture_output=True)
    seconds = time.perf_counter() - start
    if r.returncode != 0:
        sys.exit(f"{cmd}: exit code {r.returncode}\n{r.stderr.decode('utf-8', 'replace')}")
    return seconds


def shown(values: list[float]) -> str:
    def one(s: float) -> str:
        return f"{s * 1000:.0f} ms" if s < 1 else f"{s:.2f} s"

    return f"{one(statistics.median(values))} | {one(min(values))} to {one(max(values))}"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=15)
    ap.add_argument("--out", type=Path)
    args = ap.parse_args()
    lock = alone()
    version = subprocess.run([EXE, "--version"], capture_output=True, text=True).stdout.strip()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        tmp = Path(t)
        cache = tmp / "cache"
        hello = tmp / "hello.scep"
        plain = tmp / "hello.py"
        plain.write_text('print("hello")\n', encoding="utf-8", newline="\n")
        text = HELLO.read_text(encoding="utf-8")
        rows: dict[str, list[float]] = {}

        def note(name: str, seconds: float) -> None:
            rows.setdefault(name, []).append(seconds)

        for i in range(args.runs):
            shutil.rmtree(cache, ignore_errors=True)
            cache.mkdir(exist_ok=True)
            hello.write_text(f"# {i}\n{text}", encoding="utf-8", newline="\n")
            note("`scepter run`, nothing in the cache", timed([EXE, "run", hello], cache))
            # Another program: a comment alone would not be a change for the compiler.
            changed = text.replace("def main():\n", f'def main():\n    print("{i}")\n')
            hello.write_text(changed, encoding="utf-8", newline="\n")
            note("`scepter run`, after a change", timed([EXE, "run", hello], cache))
            note("`scepter run`, again", timed([EXE, "run", hello], cache))
            note(
                "`python hello.py`",
                timed([getattr(sys, "_base_executable", sys.executable), plain], cache),
            )
        assert changed != text
        out = [
            "# How long until a program runs",
            "",
            f"{time.strftime('%Y-%m-%d')}, {version}, {platform.processor()}, {platform.system()} "
            f"{platform.release()}, Python {platform.python_version()}. Medians of {args.runs}.",
            "`python bench/phase6/start_times.py`.",
            "",
            "| | median | from, to |",
            "| --- | --- | --- |",
            *(f"| {name} | {shown(v)} |" for name, v in rows.items()),
            "",
            "## Building the examples",
            "",
            "New each time; the runtime is in the cache already. Medians of 5.",
            "",
            "| | lines | `scepter build` | `scepter build --release` |",
            "| --- | --- | --- | --- |",
        ]
        every: list[float] = []
        for path in sorted((ROOT / "examples").glob("[0-9]*.scep")):
            text = path.read_text(encoding="utf-8")
            if "_error_" in path.stem:  # they show errors, and do not build
                continue
            cells = []
            for option in ([], ["--release"]):
                times = []
                for i in range(6):
                    program = tmp / f"p{i}.scep"
                    more = f'def main():\n    print("new {i} {len(every)}")\n'
                    new = text.replace("def main():\n", more)
                    program.write_text(new, encoding="utf-8", newline="\n")
                    if i == 0:  # the runtime for this way to build may be missing
                        timed([EXE, "build", *option, program, "-o", tmp / f"x{SUFFIX}"], cache)
                        continue
                    times.append(
                        timed([EXE, "build", *option, program, "-o", tmp / f"x{SUFFIX}"], cache)
                    )
                cells.append(f"{statistics.median(times) * 1000:.0f} ms")
                every.append(statistics.median(times))
            out.append(f"| {path.stem} | {len(text.splitlines())} | {' | '.join(cells)} |")
        fast, release = every[::2], every[1::2]
        out.append(
            f"| **median** | | **{statistics.median(fast) * 1000:.0f} ms** | "
            f"**{statistics.median(release) * 1000:.0f} ms** |"
        )
    lock.close()
    text = "\n".join([*out, ""])
    print(text)
    if args.out:
        args.out.write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
