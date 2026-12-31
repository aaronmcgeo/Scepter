"""Compare builds of one benchmark that differ in C flags or in the number of threads.

    python bench/phase4/ab.py gpt "now|6|" "four threads|4|" "long wait|6|-DSCT_SPINS=100000"

Each variant is `name|threads|C flags`; the others are compared with the first. All are built before
anything is timed, they take turns in an order that moves on by one every round, and only one
measurement can run on the machine at a time. "against the first": this variant's median divided by
the first one's in the same round: the median over the rounds, with the lowest and the highest. When
that range includes 1.00, no difference was shown.
"""

from __future__ import annotations

import argparse
import os
import statistics as st
import subprocess
import sys
import time
from collections import defaultdict
from collections.abc import Callable
from functools import partial
from pathlib import Path
from typing import IO

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SUFFIX = ".exe" if os.name == "nt" else ""
EXE = ROOT / "target" / "debug" / f"scepter{SUFFIX}"
sys.path.insert(0, str(ROOT / "tools"))
from awake import stay_awake  # noqa: E402

BUSY = ("cargo", "rustc", "clang", "gcc", "cc1", "scepter", "prog")


def on_battery() -> bool:
    if os.name != "nt":
        return False
    import ctypes

    status = (ctypes.c_byte * 12)()
    ctypes.windll.kernel32.GetSystemPowerStatus(ctypes.byref(status))
    return status[0] == 0  # 1: mains, -1: unknown


def on_mains[T](measure: Callable[[], T]) -> T:
    """One measurement, on mains power. Somebody can pull the plug in the middle of a race of hours:
    then what was just measured is thrown away, whatever it says, and measured again a minute after
    the plug is back. It looks before and after: a short gap in the middle of one is not seen."""
    while True:
        if not on_battery():
            result = measure()
            if not on_battery():
                return result
        print("the laptop runs on battery: waiting for the plug", file=sys.stderr, flush=True)
        while on_battery():
            time.sleep(10)
        time.sleep(60)


def code(exe: Path) -> bytes:
    """The file without what is different in every build of the same program for Windows: the time,
    which is in there twice, and the checksum. The second time is in front of the name of the
    file with debug information (`RSDS`)."""
    data = bytearray(exe.read_bytes())
    if data[:2] == b"MZ":
        head = int.from_bytes(data[60:64], "little")
        places = [head + 8, head + 88]
        debug = data.rfind(b"RSDS")
        if debug >= 28 and data[debug - 28 + 12 : debug - 28 + 16] == b"\2\0\0\0":
            places.append(debug - 28 + 4)
        for at in places:
            data[at : at + 4] = bytes(4)
    return bytes(data)


def alone() -> IO[str]:
    """Hold this for as long as something is timed. A second measurement stops here instead of
    disturbing the first; the system unlocks the file when the process ends, however it ends. The
    laptop stays awake until then."""
    if on_battery():
        sys.exit("the laptop runs on battery, where it is up to three times slower: plug it in")
    path = ROOT / "target" / "scepter" / "bench.lock"
    path.parent.mkdir(exist_ok=True)
    lock = path.open("w")
    try:
        if os.name == "nt":
            import msvcrt

            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        sys.exit("another benchmark is running: two at a time would measure each other")
    if os.name == "nt":
        names = subprocess.run(
            ["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True
        ).stdout
        running = {
            line.split('"')[1].lower().removesuffix(".exe")
            for line in names.splitlines()
            if '"' in line
        }
        if found := sorted(running & set(BUSY)):
            sys.exit(f"the machine is busy with {', '.join(found)}: wait for it, then measure")
    stay_awake()
    return lock


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("what", help="gpt, mlp or matmul")
    ap.add_argument("variants", nargs="+", help="name|threads|C flags")
    ap.add_argument("--steps", type=int, default=12)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--rest", type=float, default=3)
    args = ap.parse_args()
    lock = alone()
    out = ROOT / "target" / "scepter" / "ab"
    out.mkdir(parents=True, exist_ok=True)
    built: list[tuple[str, str, Path]] = []
    for i, variant in enumerate(args.variants):
        name, threads, flags = variant.split("|")
        exe = out / f"ab{i}{SUFFIX}"
        cmd = [str(EXE), "build", "--release", str(HERE / f"{args.what}.scep"), "-o", str(exe)]
        subprocess.run(cmd, cwd=ROOT, env=os.environ | {"SCEPTER_CFLAGS": flags}, check=True)
        built.append((name, threads, exe))
    rounds: dict[str, dict[str, list[list[float]]]] = defaultdict(lambda: defaultdict(list))
    for turn in range(args.rounds):
        for k in range(len(built)):
            name, threads, exe = built[(turn + k) % len(built)]
            time.sleep(args.rest)
            env = os.environ | {"SCEPTER_THREADS": threads}
            cmd = [str(exe), "cpu", "x" * args.steps]
            once = partial(subprocess.run, cmd, capture_output=True, text=True, cwd=ROOT, env=env)
            r = on_mains(partial(once, check=True))
            ms = defaultdict(list)
            for line in r.stdout.splitlines():
                what, value = line.split()
                if what != "peak":
                    ms[what].append(float(value))
            for what, values in ms.items():
                rounds[what][name].append(values)
    lock.close()
    for what, by_name in rounds.items():
        first = [st.median(v) for v in by_name[built[0][0]]]
        print(f"{what:32} {'median':>8} {'10%':>8} {'90%':>8}   against the first")
        for name, _, _ in built:
            each = by_name[name]
            every = sorted(x for v in each for x in v)
            tenth = len(every) // 10
            ratio = [st.median(v) / f for v, f in zip(each, first, strict=True)]
            print(
                f"  {name:30} {st.median(every):8.2f} {every[tenth]:8.2f} {every[-1 - tenth]:8.2f}"
                f"   {st.median(ratio):.2f} ({min(ratio):.2f} to {max(ratio):.2f})  n={len(every)}"
            )


if __name__ == "__main__":
    main()
