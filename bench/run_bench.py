"""Benchmark Scepter against hand-written C with hyperfine, and write bench/RESULTS.md.

For each benchmark (BENCHMARKS below) it builds
  * the C reference (bench/*.c) with the same C compiler and the flags `-O3 -march=native
    -ffp-contract=off` (the last one is also what Scepter uses, so floats come out identical);
  * the Scepter program with `scepter build --release` on the LLVM back end and on the C back end
    (integer overflow wraps; bounds and division checks stay on, see docs/decisions.md);
  * the Scepter program with `--release --unchecked` on LLVM (also no bounds and division checks);
  * with --debug, the Scepter program in the default debug mode (for scale only).
It checks that every build prints the same result, then times them all with hyperfine, and
reports each program's time against C and the geometric mean of those ratios.

Everything below the line `<!-- analysis -->` in bench/RESULTS.md is written by hand and is kept
when the numbers are regenerated.

Usage: python tools/../bench/run_bench.py [--runs N] [--warmup N] [--no-debug] [--out FILE]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
os.environ.setdefault("SCEPTER_TUNE", "off")  # the settings that everybody starts with
BENCH = ROOT / "bench"
BUILD = BENCH / "build"
EXE_SUFFIX = ".exe" if os.name == "nt" else ""
# The newer of the two builds of the compiler (a stale release build must not be measured).
SCEPTER = max(
    (ROOT / "target" / mode / ("scepter" + EXE_SUFFIX) for mode in ("debug", "release")),
    key=lambda p: p.stat().st_mtime if p.exists() else 0.0,
)
MARKER = "<!-- analysis -->"
# Extra hand-written C variants: label -> (source file, extra compiler flags).
EXTRA_C = {
    "matmul2d": {
        "C (lists layout, no checks)": ("matmul2d_lists.c", []),
        "C (lists layout, bounds checks)": ("matmul2d_lists.c", ["-DCHECKED"]),
    }
}
BENCHMARKS = {
    "nbody": "5 bodies, 1,000,000 steps: float math, structs, loops",
    "spectral_norm": "n = 1000, 10 power iterations: nested loops, calls",
    "binary_trees": "trees of depth 4 to 16 built and walked: allocation, RC, reuse",
    "fannkuch": "n = 10, every permutation: lists, integer ops",
    "mandelbrot": "1000 x 1000 points, at most 100 iterations: float math",
    "word_freq": "400,000 words written to a file, read back, split, counted in a dict: strings, "
    "maps, file I/O",
    "fib": "`fib(35)`: about 30 million recursive calls",
    "matmul": "256 x 256 `f64` matrix multiply, 10 repetitions; "
    "flat `list[f64]` in Scepter, a flat array in C",
    "matmul2d": "the same multiply with `list[list[f64]]` in Scepter and a 2D array in C",
}


def find_cc() -> str:
    """The C compiler for both sides: SCEPTER_CC, or clang, or gcc."""
    env = os.environ.get("SCEPTER_CC")
    if env:
        return env
    for name in ("clang", "gcc"):
        if shutil.which(name):
            return name
    sys.exit("error: no C compiler (clang or gcc) found")


def run(cmd: list[str], **kwargs) -> subprocess.CompletedProcess:
    return subprocess.run(cmd, check=True, capture_output=True, text=True, **kwargs)


def output(cmd: list[str]) -> str:
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=30).stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return ""


def machine() -> dict[str, str]:
    cpu = ""
    if os.name == "nt":
        cpu = output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_Processor | Select-Object -First 1).Name",
            ]
        )
        mem = output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                "[math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory/1GB,1)",
            ]
        )
    else:
        info = Path("/proc/cpuinfo")
        if info.exists():
            for line in info.read_text().splitlines():
                if line.startswith("model name"):
                    cpu = line.split(":", 1)[1].strip()
                    break
        mem = ""
        meminfo = Path("/proc/meminfo")
        if meminfo.exists():
            kb = int(meminfo.read_text().split()[1])
            mem = f"{kb / 1024 / 1024:.1f}"
    cc = find_cc()
    return {
        "cpu": cpu or platform.processor() or "unknown",
        "cores": str(os.cpu_count()),
        "memory": f"{mem} GB" if mem else "unknown",
        "os": platform.platform(),
        "cc": (output([cc, "--version"]).splitlines() or [cc])[0],
        "rustc": output(["rustc", "--version"]),
        "hyperfine": output(["hyperfine", "--version"]),
        "commit": output(["git", "rev-parse", "--short", "HEAD"]),
    }


def build_all(include_debug: bool) -> dict[str, dict[str, Path]]:
    cc = find_cc()
    BUILD.mkdir(exist_ok=True)
    env = {**os.environ, "SCEPTER_CC": cc}
    built: dict[str, dict[str, Path]] = {}
    for name in BENCHMARKS:
        variants: dict[str, Path] = {}
        c_exe = BUILD / f"{name}_c{EXE_SUFFIX}"
        run(
            [
                cc,
                "-std=c11",
                "-O3",
                "-march=native",
                "-ffp-contract=off",
                "-o",
                str(c_exe),
                str(BENCH / f"{name}.c"),
            ]
            + (["-lm"] if os.name != "nt" else [])
        )
        variants["C (hand-written)"] = c_exe
        for label, (source, flags) in EXTRA_C.get(name, {}).items():
            slug = "".join(c for c in label.replace(" ", "_") if c.isalnum() or c == "_")
            exe = BUILD / f"{name}_{slug}{EXE_SUFFIX}"
            run(
                [
                    cc,
                    "-std=c11",
                    "-O3",
                    "-march=native",
                    "-ffp-contract=off",
                    *flags,
                    "-o",
                    str(exe),
                    str(BENCH / source),
                ]
                + (["-lm"] if os.name != "nt" else [])
            )
            variants[label] = exe
        for label, flags in [
            ("Scepter LLVM --release", ["--release", "--backend", "llvm"]),
            ("Scepter C --release", ["--release", "--backend", "c"]),
            (
                "Scepter LLVM --release --unchecked",
                ["--release", "--unchecked", "--backend", "llvm"],
            ),
            *([("Scepter debug", [])] if include_debug else []),
        ]:
            exe = BUILD / f"{name}_{label.replace(' ', '_').replace('-', '')}{EXE_SUFFIX}"
            run(
                [str(SCEPTER), "build", str(BENCH / f"{name}.scep"), "-o", str(exe), *flags],
                env=env,
                cwd=ROOT,
            )
            variants[label] = exe
        built[name] = variants
    return built


def same_token(a: str, b: str) -> bool:
    """Numbers compare by value (C prints 17 digits, Scepter the shortest exact form)."""
    try:
        x, y = float(a), float(b)
    except ValueError:
        return a == b
    return abs(x - y) <= 1e-12 * max(1.0, abs(y))


def check_results(built: dict[str, dict[str, Path]]) -> None:
    """Every variant of a benchmark must print the same result."""
    for name, variants in built.items():
        results = {
            label: run([str(exe)], cwd=ROOT).stdout.split() for label, exe in variants.items()
        }
        reference = results["C (hand-written)"]
        for label, got in results.items():
            same = len(got) == len(reference) and all(
                same_token(a, b) for a, b in zip(got, reference, strict=True)
            )
            if not same:
                sys.exit(
                    f"error: {name}: {label} printed {got}, the C reference printed {reference}"
                )


def time_all(
    built: dict[str, dict[str, Path]], runs: int, warmup: int
) -> dict[str, dict[str, dict]]:
    timings: dict[str, dict[str, dict]] = {}
    with tempfile.TemporaryDirectory() as td:
        for name, variants in built.items():
            export = Path(td) / f"{name}.json"
            cmd = ["hyperfine", "-N", "--warmup", str(warmup), "--runs", str(runs)]
            cmd += ["--export-json", str(export)]
            for label, exe in variants.items():
                cmd += ["-n", label, f'"{exe}"']  # quoted: the repository path has a space
            print(f"timing {name} ...", flush=True)
            run(cmd, cwd=ROOT)
            data = json.loads(export.read_text())
            # hyperfine lists the results in the order of the commands (the labels' order)
            results = [
                r["summary"]["time_wall_clock"] if "summary" in r else r for r in data["results"]
            ]
            timings[name] = dict(zip(variants, results, strict=True))
    return timings


def report(timings: dict, info: dict[str, str], runs: int, warmup: int, peaks: list[str]) -> str:
    lines = ["# Benchmarks", ""]
    lines += [
        "Scepter against hand-written C, timed with [hyperfine](https://github.com/sharkdp/hyperfine)",
        f"({runs} runs after {warmup} warm-up runs). Regenerate with `python tasks.py bench`.",
        "All numbers below were measured; the analysis at the end was written from them.",
        "",
        "## Machine",
        "",
    ]
    for key, label in [
        ("cpu", "CPU"),
        ("cores", "Logical cores"),
        ("memory", "Memory"),
        ("os", "OS"),
        ("cc", "C compiler (both sides)"),
        ("rustc", "Rust"),
        ("hyperfine", "Timing tool"),
        ("commit", "Scepter commit"),
    ]:
        lines.append(f"- {label}: {info.get(key, '')}")
    lines += [
        "",
        "C reference flags: `-std=c11 -O3 -march=native -ffp-contract=off`.",
        "Scepter `--release` compiles the generated LLVM IR (or C) with clang at",
        "`-O3 -march=native",
        "-fwrapv -ffp-contract=off`, with link-time optimization on the LLVM back end:",
        "integer arithmetic wraps, bounds and division checks stay on.",
        "`--unchecked` also removes those. See docs/decisions.md.",
        "",
    ]
    lines += summary(timings) + peaks
    for name, desc in BENCHMARKS.items():
        rows = timings[name]
        base = rows["C (hand-written)"]["median"]
        lines += [
            f"## {name}: {desc}",
            "",
            "| Program | Median | Mean | Min | Std dev | Versus C (median) |",
            "| --- | ---: | ---: | ---: | ---: | ---: |",
        ]
        for label, r in rows.items():
            diff = (r["median"] / base - 1.0) * 100.0
            versus = "reference" if label == "C (hand-written)" else f"{diff:+.1f}%"
            lines.append(
                f"| {label} | {r['median'] * 1000:.1f} ms | {r['mean'] * 1000:.1f} ms | "
                f"{r['min'] * 1000:.1f} ms | {r['stddev'] * 1000:.1f} ms | {versus} |"
            )
        lines.append("")
    return "\n".join(lines)


def peak_mb(exe: Path) -> float:
    """The most physical memory one run of `exe` held, in MB (peak working set / max RSS)."""
    with subprocess.Popen([str(exe)], cwd=ROOT, stdout=subprocess.DEVNULL) as p:
        if os.name != "nt":
            return os.wait4(p.pid, 0)[2].ru_maxrss / 1024
        import ctypes
        from ctypes import wintypes

        class Counters(ctypes.Structure):
            _fields_ = [
                ("cb", wintypes.DWORD),
                ("faults", wintypes.DWORD),
                ("peak", ctypes.c_size_t),
                ("rest", ctypes.c_size_t * 7),
            ]

        p.wait()
        c = Counters()
        c.cb = ctypes.sizeof(c)
        handle = wintypes.HANDLE(int(p._handle))  # still open: the counters outlive the process
        ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(c), c.cb)
        return c.peak / 1024 / 1024


def memory(built: dict[str, dict[str, Path]]) -> list[str]:
    lines = [
        "## Peak memory (MB, one run each)",
        "",
        "| Benchmark | C (hand-written) | Scepter LLVM --release | Ratio |",
        "| --- | ---: | ---: | ---: |",
    ]
    for name, variants in built.items():
        c = peak_mb(variants["C (hand-written)"])
        s = peak_mb(variants["Scepter LLVM --release"])
        lines.append(f"| {name} | {c:.1f} | {s:.1f} | {s / c:.2f} |")
    return [*lines, ""]


def summary(timings: dict) -> list[str]:
    """Each Scepter build's median time over C's, per benchmark, and the geometric mean."""
    labels = [
        label
        for label in next(iter(timings.values()))
        if label.startswith("Scepter") and label != "Scepter debug"
    ]
    lines = [
        "## Summary: time relative to C (1.00 = as fast as C, lower is faster)",
        "",
        "| Benchmark | " + " | ".join(labels) + " |",
        "| --- |" + " ---: |" * len(labels),
    ]
    logs = {label: 0.0 for label in labels}
    for name, rows in timings.items():
        base = rows["C (hand-written)"]["median"]
        cells = []
        for label in labels:
            ratio = rows[label]["median"] / base
            logs[label] += math.log(ratio)
            cells.append(f"{ratio:.2f}")
        lines.append(f"| {name} | " + " | ".join(cells) + " |")
    n = len(timings)
    lines.append(
        "| **geometric mean** | "
        + " | ".join(f"**{math.exp(logs[label] / n):.2f}**" for label in labels)
        + " |"
    )
    lines.append("")
    return lines


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=15)
    ap.add_argument("--warmup", type=int, default=2)
    ap.add_argument("--debug", action="store_true", help="also time the debug-mode Scepter build")
    ap.add_argument("--out", type=Path, default=BENCH / "RESULTS.md")
    args = ap.parse_args()

    if not SCEPTER.exists():
        sys.exit(f"error: build the compiler first (missing {SCEPTER})")
    if not shutil.which("hyperfine"):
        sys.exit("error: hyperfine is not installed (winget install sharkdp.hyperfine)")
    info = machine()
    built = build_all(include_debug=args.debug)
    check_results(built)
    timings = time_all(built, args.runs, args.warmup)
    text = report(timings, info, args.runs, args.warmup, memory(built))

    kept = ""
    if args.out.exists():
        old = args.out.read_text(encoding="utf-8")
        if MARKER in old:
            kept = old[old.index(MARKER) :]
    if not kept:
        kept = MARKER + "\n\n## Analysis\n\n(written after the first measurement)\n"
    args.out.write_text(text + "\n" + kept, encoding="utf-8", newline="\n")
    print(text)
    print(f"\nwrote {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
