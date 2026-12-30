"""Kernels for every processor, and settings that are measured (docs/tuning.md):

1. bits: other settings and other numbers of threads change nothing, not even the last digit.
2. file: what `scepter tune` writes, who reads it, and what happens to a file with nonsense in it.
3. levels: one portable program with every level of kernels that this processor can run, and with
   Intel's emulator (SCEPTER_SDE=path of sde.exe) also those it cannot. `--suites` runs the large
   test suites on every level too.

Usage: python tools/tune_test.py [--suites] [--only bits|file|levels]
"""

from __future__ import annotations

import argparse
import json
import math
import os
import platform
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import llm_test
import llm_tiny
from llm_common import EXE, ROOT, build, check, failed

COMPILER = ROOT / "target" / "debug" / f"scepter{EXE}"
X86 = platform.machine().lower() in ("amd64", "x86_64")
LEVELS = (
    ["plain", "sse4.2", "avx2", "avx2-vnni", "avx512-vnni"] if X86 else ["neon", "neon-dotprod"]
)
# Processors of Intel's emulator, and the kernels that belong to them.
EMULATED = {
    "p4p": "plain",
    "nhm": "sse4.2",
    "ivb": "sse4.2",
    "hsw": "avx2",
    "skx": "avx2",
    "adl": "avx2-vnni",
    "spr": "avx512-vnni",
}


def start(cmd: list[object], **env: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [*map(str, cmd)],
        capture_output=True,
        encoding="utf-8",
        errors="replace",
        env={**os.environ, **env},
        cwd=ROOT,
        timeout=900,
    )


def portable(name: str) -> Path:
    os.environ["SCEPTER_PORTABLE"] = "1"
    exe = build(name, True).replace(ROOT / "target" / "scepter" / "llm" / f"{name}-portable{EXE}")
    del os.environ["SCEPTER_PORTABLE"]
    return exe


def numbers(text: str) -> list[list[float]]:
    out = []
    for line in text.splitlines():
        found = re.findall(r"-?\d+\.\d+(?:e[+-]?\d+)?|nan|inf", line)
        out.append([float(v) for v in found])
    return out


def bits(exe: Path, weights: Path, tmp: Path) -> None:
    """The same text with block sizes from tiny to larger than the matrices, and 1 to 13 threads."""
    first = start([exe, weights], SCEPTER_TUNE="off", SCEPTER_THREADS="8")
    check(first.returncode == 0 and len(first.stdout) > 100000, f"bits: {first.stderr[-300:]}")
    check("NOT THE SAME" not in first.stdout, "bits: several rows are not like one")
    head = who(tmp)
    rng = random.Random(4)
    sets: list[dict[str, int]] = [
        {
            "depth": 32,
            "rows": 1,
            "columns": 32,
            "block": 1024,
            "ahead": 0,
            "serial": 0,
            "in_place": 0,
        },
        {"depth": 8192, "rows": 1000, "columns": 8192, "block": 1 << 24, "serial": 1 << 24},
    ]
    for _ in range(8):
        sets.append(
            {
                "depth": rng.randrange(32, 1200),
                "rows": rng.randrange(1, 40),
                "columns": 32 * rng.randrange(1, 12),
                "block": rng.randrange(1024, 200000),
                "ahead": 64 * rng.randrange(0, 80),
                "serial": rng.randrange(0, 200000),
                "in_place": rng.choice([0, 40, 100, 1 << 30]),
            }
        )
    path = tmp / "settings.json"
    for i, s in enumerate(sets):
        path.write_text(json.dumps({**head, **s}, indent=2), encoding="utf-8")
        threads = str([1, 8, 3, 2, 5, 13][i % 6])
        r = start(
            [exe, weights], SCEPTER_TUNE=str(path), SCEPTER_THREADS=threads, SCEPTER_VERBOSE="1"
        )
        check("settings from tune.json" in r.stderr, f"bits: {s} was not read: {r.stderr[:300]}")
        check(r.stdout == first.stdout, f"bits: {s} with {threads} threads gives other numbers")
    size = len(first.stdout) >> 20
    print(f"bits: {len(sets)} settings and 1 to 13 threads: {size} MB of numbers, all the same")


def copies(exe: Path, weights: Path) -> None:
    """A processor with less than 512 KB of second-level cache for a core copies the left matrix of
    a product when its rows are far apart. Linux says itself how large the cache is."""
    r = start([exe, weights], SCEPTER_TUNE="off", SCEPTER_VERBOSE="1")
    found = re.search(r"rows further apart than (\d+) are copied", r.stderr)
    limit = int(found[1]) if found else None
    check(limit in (None, 1024), f"copies: {r.stderr[:300]}")
    cpus = Path("/sys/devices/system/cpu")
    sizes = []
    for index in cpus.glob("cpu[0-9]*/cache/index[0-9]*"):
        # Some virtual machines do not say everything.
        if not all((index / x).is_file() for x in ("level", "size", "shared_cpu_list")):
            continue
        if (index / "level").read_text().strip() != "2":
            continue
        size = (index / "size").read_text().strip()
        kilobytes = int(size.rstrip("KM")) * (1024 if size.endswith("M") else 1)

        def count(text: str) -> int:
            parts = [p.split("-") for p in text.strip().split(",")]
            return sum(int(p[-1]) - int(p[0]) + 1 for p in parts)

        sharing = count((index / "shared_cpu_list").read_text())
        core = count((index.parent.parent / "topology" / "thread_siblings_list").read_text())
        sizes.append(kilobytes // max(1, sharing // core))
    if not sizes:
        print(f"copies: nothing to compare with here; the limit is {limit}")
        return
    want = 1024 if min(sizes) < 512 else None
    check(limit == want, f"copies: {min(sizes)} KB for a core, and the limit is {limit}")
    print(f"copies: {min(sizes)} KB of second-level cache for a core: the limit is {limit}")


def begins(tmp: Path) -> None:
    """From how many threads the tuner starts, whatever it measures then. With tied
    threads (Windows, fast and slow cores) it must be all of them for reading: 6 of 8 were 7 to 14%
    slower in whole texts."""
    program = tmp / "kinds.scep"
    lines = ["from orb import cpu", "", "for k in cpu.topology().kinds:", "    print(k.count)", ""]
    program.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    compiler = ROOT / "target" / "debug" / f"scepter{EXE}"
    kinds = [int(x) for x in start([compiler, "run", program]).stdout.split()]
    r = start([compiler, "tune"], SCEPTER_TUNE=str(tmp / "begins.json"), SCEPTER_PIN="")
    threads = re.search(r"kernels, (\d+) threads", r.stdout)
    line = r"threads that (read|write)\D+(\d+) +(?:as before|\d+% faster than (\d+))"
    found = re.findall(line, r.stdout)
    check(bool(threads) and len(found) == 2, f"begins: {r.stdout} {r.stderr[-300:]}")
    cores = int(threads[1]) if threads else 0
    got = {what: int(before or picked) for what, picked, before in found}
    tied = sys.platform == "win32" and len(kinds) > 1 and kinds[0] > 1
    want = {
        "read": cores if tied else max(1, cores * 3 // 4),
        "write": kinds[0] if tied else max(1, cores // 2),
    }
    check(got == want, f"begins: with {got}, not {want}; {kinds} cores")
    print(f"begins: {kinds} cores, {cores} threads: the tuner starts with {got}")


def who(tmp: Path) -> dict[str, object]:
    """The first lines of the file: for which processor and version it is."""
    path = tmp / "who.json"
    if not path.exists():
        r = start([COMPILER, "tune"], SCEPTER_TUNE=str(path))
        check(r.returncode == 0 and "GB/s" in r.stdout, f"file: scepter tune: {r.stderr[-300:]}")
    return dict(list(json.loads(path.read_text(encoding="utf-8")).items())[:4])


def file(tmp: Path) -> None:
    head = who(tmp)
    check(list(head) == ["scepter", "processor", "kernels", "threads"], f"file: {head}")
    folder = tmp / "tiny"
    llm_tiny.make(folder)
    exe = build("run", False)
    call: list[object] = [exe, folder / "model.gguf", "say", "a", 12]
    want = start(call, SCEPTER_TUNE="off")
    check(want.returncode == 0 and "measuring" not in want.stderr, f"file: {want.stderr[-300:]}")
    path = tmp / "ünd so" / "tune.json"
    path.parent.mkdir()
    first, second = (start(call, SCEPTER_TUNE=str(path)) for _ in range(2))
    check("measuring this processor, once" in first.stderr, "file: the first run measures")
    check(second.stderr == "", f"file: the second run does not measure: {second.stderr[:200]}")
    check(first.stdout == second.stdout == want.stdout, "file: measuring changes the answer")
    check(path.exists() and len(list(path.parent.iterdir())) == 1, "file: one file is left")
    good = path.read_text(encoding="utf-8")
    values = json.loads(good)
    check(values["memory"] > 0 and values["peak"] > 0, f"file: {values}")
    # Numbers of threads that were measured with a core for each do not count without that.
    chat = build("chat", False, "examples/llm")
    ask = [chat, "--model", folder / "model.gguf", "--prompt", "a", "--max-tokens", 1]
    cores = int(head["threads"])  # type: ignore[call-overload]
    settings = {**values, "read_threads": cores, "write_threads": 3, "tied": 1}
    path.write_text(json.dumps(settings, indent=2), encoding="utf-8")
    r = start(ask, SCEPTER_TUNE=str(path), SCEPTER_PIN="off")
    want_threads = f"threads {cores} for reading, {max(1, cores // 2)} for writing"
    check(want_threads in r.stdout, f"file: tied and not tied: {r.stdout[-400:]} {r.stderr[-300:]}")
    settings["tied"] = 0
    path.write_text(json.dumps(settings, indent=2), encoding="utf-8")
    r = start(ask, SCEPTER_TUNE=str(path), SCEPTER_PIN="off")
    check("reading, 3 for writing" in r.stdout, f"file: not tied: {r.stdout[-400:]}")
    # Of another version or processor: measured again. Nonsense: the sizes stay possible.
    path.write_text(good.replace(str(head["scepter"]), "0.0.1"), encoding="utf-8")
    again = start(call, SCEPTER_TUNE=str(path))
    check("measuring" in again.stderr and again.stdout == want.stdout, "file: another version")
    line = [f"{json.dumps(k)}: {json.dumps(v)}" for k, v in head.items()]
    for wrong in ["-5", "0", "1e99", "nan", '"x"', "", "33.7", "99999999999999999999"]:
        rest = [f'"{k}": {wrong}' for k in values if k not in head]
        path.write_text("{\n  " + ",\n  ".join(line + rest) + "\n}\n", encoding="utf-8")
        r = start(call, SCEPTER_TUNE=str(path))
        check(
            r.returncode == 0 and r.stdout == want.stdout,
            f"file: values {wrong!r}: {r.stderr[-300:]}",
        )
    rng = random.Random(9)
    for _ in range(40):
        data = bytearray(good.encode())
        for _ in range(rng.randrange(1, 30)):
            data[rng.randrange(len(data))] = rng.randrange(256)
        if rng.random() < 0.3:
            del data[rng.randrange(len(data)) :]
        path.write_bytes(data)
        r = start([exe, folder / "nothing.gguf", "say", "a", 1], SCEPTER_TUNE=str(path))
        check(
            r.returncode == 1 and "E0601" in r.stdout,
            f"file: damaged: {r.stdout} {r.stderr[-300:]}",
        )
    nowhere = tmp / "no" / "such" / "folder" / "tune.json"
    r = start(call, SCEPTER_TUNE=str(nowhere))
    check(r.returncode == 0 and r.stdout == want.stdout, "file: a folder that is not there")
    print("file: measured once, read afterwards, 8 kinds of nonsense and 40 damaged files: fine")


def apart(x: float, y: float) -> float:
    """Not a number, on one side only, is infinitely far away: it must not get lost in `max`."""
    if x == y or (x != x and y != y):
        return 0.0
    return abs(x - y) if x == x and y == y else math.inf


def levels(weights: Path) -> None:
    """Different kernels round differently, so the numbers only have to be close. The plain ones
    multiply quantized weights with exact activations, all others with activations of 8 bits."""
    exe = portable("same_bits")
    results: dict[str, list[list[float]]] = {}
    names: list[str] = []
    not_here = []
    sde = os.environ.get("SCEPTER_SDE", "")
    for level in LEVELS:
        r = start([exe, weights], SCEPTER_CPU=level, SCEPTER_VERBOSE="1", SCEPTER_TUNE="off")
        if "cannot run these kernels" in r.stderr:
            if sde == "" or level != "avx512-vnni":
                not_here.append(level)
                continue
            r = start(
                [sde, "-spr", "--", exe, weights],
                SCEPTER_CPU=level,
                SCEPTER_VERBOSE="1",
                SCEPTER_TUNE="off",
            )
        check(
            r.returncode == 0 and f"scepter: {level} kernels" in r.stderr,
            f"levels: {level}: {r.stderr[-300:]}",
        )
        results[level] = numbers(r.stdout)
        names = r.stdout.splitlines()
        check("NOT THE SAME" not in r.stdout, f"levels: {level}: several rows are not like one")
    done = list(results)
    for level, other in zip(done, done[1:], strict=False):
        have, want = results[level], results[other]
        worst = 0.0
        check([len(x) for x in have] == [len(x) for x in want], f"levels: {level}: other shapes")
        for name, a, b in zip(names, have, want, strict=False):
            # With exact activations another neuron can be just above the border.
            if level == "plain" and name.startswith("neurons q"):
                continue
            most = max((abs(v) for v in b), default=1.0) or 1.0
            worst = max([worst, *(apart(x, y) / most for x, y in zip(a, b, strict=False))])
        limit = 0.03 if level == "plain" else 1e-5
        check(worst < limit, f"levels: {level} and {other} are {worst} apart")
        print(f"levels: {level} and {other}: at most {worst:.0e} apart")
    r = start([exe, weights], SCEPTER_CPU="none", SCEPTER_TUNE="off")
    check(
        r.returncode == 70 and "no such kernels" in r.stderr, "levels: a name that does not exist"
    )
    print(
        f"levels: right with {', '.join(done)}"
        + (f"; not on this processor: {', '.join(not_here)}" if not_here else "")
    )
    if not X86:
        return
    if sde == "":
        print("levels: other processors: skipped, SCEPTER_SDE is not set (docs/tuning.md)")
        return
    small = ROOT / "target" / "scepter" / "llm" / f"level{EXE}"
    native = ROOT / "target" / "scepter" / "llm" / f"level-native{EXE}"
    for out, more in ((small, ["--portable"]), (native, [])):
        subprocess.run(
            [COMPILER, "build", "--release", *more, "tests/llm/level.scep", "-o", out],
            cwd=ROOT,
            check=True,
        )
    for cpu, level in EMULATED.items():
        r = start([sde, f"-{cpu}", "--", small])
        check(
            r.stdout.split() == [level, "ok"], f"levels: {cpu}: {r.stdout[:100]} {r.stderr[-300:]}"
        )
    r = start([sde, "-nhm", "--", native])
    check(
        r.returncode == 70 and "E0512" in r.stderr,
        f"levels: a native program on Nehalem: {r.stderr[-300:]}",
    )
    print(f"levels: {len(EMULATED)} emulated processors choose their kernels; a native program")
    print("        stops there with E0512")


def suites() -> None:
    sde = os.environ.get("SCEPTER_SDE", "")
    for level in LEVELS:
        env = {"SCEPTER_PORTABLE": "1", "SCEPTER_CPU": level, "SCEPTER_TUNE": "off"}
        probe = start([COMPILER, "run", "tests/llm/level.scep"], **env)
        if "cannot run these kernels" in probe.stderr:
            if sde == "" or level != "avx512-vnni":
                print(f"suites: {level}: skipped, not on this processor")
                continue
            env["SCEPTER_RUN_WITH"] = f"{sde} -spr --"
        for cmd in (
            ["tests/orb_vs_torch/ops.py"],
            ["tests/orb_vs_torch/nn.py"],
            ["tools/llm_test.py", "--only", "small"],
            ["tools/llm_test.py", "--only", "tiny", "--fuzz", "20"],
            ["tools/scep_test.py", "--backend", "native", "--dir", "tests/native"],
        ):
            if "torch" in cmd[0] and not has_torch():
                continue
            r = start([sys.executable, *cmd], **env)
            check(
                r.returncode == 0,
                f"suites: {level}: {' '.join(cmd)}: {(r.stdout + r.stderr)[-500:]}",
            )
        print(f"suites: {level}: done", flush=True)


def has_torch() -> bool:
    return (
        subprocess.run([sys.executable, "-c", "import torch"], capture_output=True).returncode == 0
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--suites", action="store_true")
    ap.add_argument("--only", choices=["bits", "file", "levels"])
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    with tempfile.TemporaryDirectory(prefix="scepter tune ") as d:
        tmp = Path(d)
        weights = tmp / "products.gguf"
        llm_test.product_file(weights)
        if args.only in (None, "bits"):
            exe = build("same_bits", True)
            copies(exe, weights)
            bits(exe, weights, tmp)
            begins(tmp)
        if args.only in (None, "file"):
            file(tmp)
        if args.only in (None, "levels"):
            levels(weights)
    if args.suites:
        suites()
    print("tune_test:", f"{len(failed)} failed" if failed else "all passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
