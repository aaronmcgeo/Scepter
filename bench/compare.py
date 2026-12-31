"""Race the last release against the working tree, on every benchmark, before every
release: `python tasks.py bench-compare`.

    python bench/compare.py [--base v0.3.0] [--threads 4,6,8] [--rounds 4] [--record NAME]
                            [--only orb|c]

Numbers from another day are no use here: the same build differs by more than 5% from one hour to
the next. So the base is built again, from its tag, and everything takes turns on the same machine:
the base, the working tree, the base once more, and PyTorch (for Orb) or hand-written C. The base
against itself shows the noise.

A row fails when the working tree is more than 5% slower than the base, beyond what the base differs
from itself: ratio / max(1, ratio of the base to itself) > 1.05. The ratios are medians over the
rounds. Exit code 1 if any row fails, or if a program printed something unexpected. A row cannot
fail when the base and the working tree made the same program, byte for byte without the time of the
build: then every difference is noise, and the table says so.

While the base differs from itself by more than 5%, a program gets more rounds, up to three times as
many. That rule does not look at the working tree, and every timing counts.

A row in PINNED is raced against the release named there, not against the last one, so that a slower
release does not become its base. --base TAG is for all rows.

--record NAME: put the results as a new set on top of bench/history.md, unless something failed.
"""

from __future__ import annotations

import argparse
import datetime
import math
import os
import random
import statistics as st
import subprocess
import sys
import time
import zipfile
from collections import defaultdict
from functools import partial
from pathlib import Path

BENCH = Path(__file__).resolve().parent
ROOT = BENCH.parent
os.environ.setdefault("SCEPTER_TUNE", "off")  # the settings that everybody starts with
sys.path[:0] = [str(BENCH), str(BENCH / "phase4")]
from ab import alone, code, on_mains, stay_awake  # noqa: E402
from run import compile_works, compiled, pytorch, show  # noqa: E402
from run_bench import BENCHMARKS, find_cc  # noqa: E402

SUFFIX = ".exe" if os.name == "nt" else ""
WORK = ROOT / "target" / "scepter" / "compare"
ORB = ("matmul", "mlp", "gpt")
LIMIT = 1.05
# 9% slower in v0.6.0, because of where its code stands in memory (KNOWN_ISSUES.md). Take it out
# when it is as fast as in v0.5.0 again.
PINNED = {"fannkuch": "v0.5.0"}
MORE = 3  # times as many rounds, at most, while the base differs from itself
odd: list[str] = []  # runs that printed something unexpected
Rounds = dict[str, dict[str, list[list[float]]]]  # row -> who -> one list per round


def call(cmd: list[str], cwd: Path = ROOT, **env: str) -> str:
    r = subprocess.run(cmd, cwd=cwd, env=os.environ | env, capture_output=True, text=True)
    if r.returncode != 0:
        sys.exit(f"{' '.join(cmd)}\n{r.stdout[-2000:]}{r.stderr[-2000:]}")
    return r.stdout


def compiler_of(tag: str) -> Path:
    """The compiler as it was at a tag, built from the repository's own history."""
    commit = call(["git", "rev-parse", f"{tag}^{{commit}}"]).strip()
    folder = WORK / f"{tag}-{commit[:10]}"
    exe = folder / "target" / "debug" / f"scepter{SUFFIX}"
    if not exe.exists():
        print(f"building {tag} ...", flush=True)
        folder.mkdir(parents=True, exist_ok=True)
        archive = WORK / "source.zip"
        call(["git", "archive", "--format=zip", "-o", str(archive), commit])
        with zipfile.ZipFile(archive) as z:
            z.extractall(folder)
        archive.unlink()
        build = ["cargo", "build", "-q", "-p", "scepter-driver"]
        call(build, folder, CARGO_TARGET_DIR=str(folder / "target"))
    return exe


def build(compiler: Path, home: Path, program: str, name: str) -> Path:
    """`program` as it is today; where an old compiler does not know something, as it was then."""
    out = WORK / f"{name}{SUFFIX}"
    for source in (ROOT / program, home / program):
        cmd = [str(compiler), "build", "--release", str(source), "-o", str(out)]
        r = subprocess.run(cmd, cwd=home, capture_output=True, text=True)
        if r.returncode == 0:
            return out
    sys.exit(f"{compiler} cannot build {program}:\n{r.stderr[-2000:]}")


def timings(cmd: list[str], threads: int) -> dict[str, list[float]]:
    """Run a benchmark program and read its lines, `name milliseconds`. Anything else in its output
    is a bug: keep it, measure again, and fail in the end."""
    while True:
        line = ""
        text = call(cmd, SCEPTER_THREADS=str(threads))
        ms: dict[str, list[float]] = defaultdict(list)
        try:
            for line in text.splitlines():
                row, value = line.split()
                if row != "peak":
                    ms[row].append(float(value))
        except ValueError:
            kept = WORK / f"odd-output-{len(odd)}.txt"
            kept.write_text(f"{cmd} on {threads} threads\n{text}", encoding="utf-8")
            odd.append(f"{Path(cmd[0]).name}: {line!r}, all of it in {kept}")
            print("unexpected output from", odd[-1], flush=True)
            if len(odd) > 5:
                sys.exit("too many of these")
            continue
        return ms


def calm(rounds: Rounds, rows: list[str]) -> bool:
    """Is the base as fast as itself, within the limit, in all of these rows?"""
    noise = [against(rounds[row], "base again", "base") for row in rows]
    return all(1 / LIMIT <= n <= LIMIT for n in noise)


def orb_once(
    exes: dict[str, Path], what: str, name: str, threads: int, steps: int
) -> dict[str, list[float]]:
    ms: dict[str, list[float]] = defaultdict(list)
    if name == "PyTorch":
        pytorch(what, threads, steps, ms)
    elif name == "torch.compile":
        compiled(what, threads, steps, ms)
    else:
        exe = exes[f"orb {what} {name.split()[0]}"]  # `matmul` is in both suites
        ms = timings([str(exe), "cpu", "x" * steps], threads)
    return ms


def c_once(exe: str) -> float:
    start = time.perf_counter()
    subprocess.run([exe], cwd=ROOT, stdout=subprocess.DEVNULL, check=True)
    return (time.perf_counter() - start) * 1000


def orb_rows(
    exes: dict[str, Path], args: argparse.Namespace, threads: int, compile_: bool
) -> Rounds:
    rounds: Rounds = defaultdict(lambda: defaultdict(list))
    order = random.Random(threads)
    for what in ORB:
        who = ["base", "now", "base again", "PyTorch"]
        if compile_ and what == "gpt":
            who.append("torch.compile")
        rows: set[str] = set()
        for turn in range(args.rounds * MORE):
            if turn and turn % args.rounds == 0 and calm(rounds, sorted(rows)):
                break
            order.shuffle(
                who
            )  # in a fixed order one would always run on the chip another one heated
            for name in who:
                time.sleep(args.rest)
                ms = on_mains(partial(orb_once, exes, what, name, threads, args.steps))
                for row, values in ms.items():
                    rounds[row][name].append(values)
                    rows.add(row)
    return rounds


def c_rows(exes: dict[str, Path], args: argparse.Namespace) -> Rounds:
    rounds: Rounds = defaultdict(lambda: defaultdict(list))
    order = random.Random(0)
    who = ["C", "base", "now", "base again"]
    for what in BENCHMARKS:
        time.sleep(args.rest)
        for turn in range(args.runs * MORE + 1):
            if turn > 1 and turn % args.runs == 1 and calm(rounds, [what]):
                break
            order.shuffle(who)
            for name in who:
                exe = str(exes[f"{what} {name.split()[0]}"])
                ms = on_mains(partial(c_once, exe))
                if turn > 0:  # the first one warms up
                    rounds[what][name].append([ms])
    return rounds


def against(by: dict[str, list[list[float]]], a: str, b: str) -> float:
    """How a compares with b: the ratio of each round, then the median over the rounds."""
    return st.median(st.median(x) / st.median(y) for x, y in zip(by[a], by[b], strict=True))


def table(rounds: Rounds, other: str, base: str, slow: list[str], same: set[str]) -> list[str]:
    head = ["", "Scepter, ms", f"{other}, ms", "Ratio", f"Against {base}", f"{base} against itself"]
    head.append("Timings")
    if other == "PyTorch":
        head += ["torch.compile, ms", "Ratio"]
    lines = ["| " + " | ".join(head) + " |", "| --- " * len(head) + "|"]
    logs = []
    for row, by in rounds.items():
        every = {name: [x for r in rs for x in r] for name, rs in by.items()}
        ratio = st.median(every["now"]) / st.median(every[other])
        change, noise = against(by, "now", "base"), against(by, "base again", "base")
        logs.append(math.log(ratio))
        mark = ""
        if row in same:
            mark = " (same program)"
        elif change / max(1.0, noise) > LIMIT:
            slow.append(f"{row}: {change:.2f} (the base against itself: {noise:.2f})")
            mark = " **slower**"
        cells = [row, show(every["now"]), show(every[other]), f"{ratio:.2f}", f"{change:.2f}{mark}"]
        cells += [f"{noise:.2f}", str(len(every["now"]))]
        if other == "PyTorch":
            c = every.get("torch.compile")
            cells += [show(c), f"{st.median(every['now']) / st.median(c):.2f}"] if c else ["-", "-"]
        lines.append("| " + " | ".join(cells) + " |")
    if other == "C":
        mean = math.exp(sum(logs) / len(logs))
        lines.append(f"| **geometric mean** | | | **{mean:.2f}** | | | |")
    return lines


def record(name: str, text: str) -> None:
    path = BENCH / "history.md"
    old = path.read_text(encoding="utf-8")
    at = old.index("\n## ")
    path.write_text(f"{old[:at]}\n## {name}\n\n{text}\n{old[at:]}", encoding="utf-8", newline="\n")


def program(home: Path, name: str) -> str:
    """Releases before v0.5 have `.sct` files."""
    return next(f for f in (f"{name}.scep", f"{name}.sct") if (home / f).exists())


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", help="a tag; the last release if left out")
    ap.add_argument("--threads", default="4,6,8")
    ap.add_argument("--rounds", type=int, default=4)
    ap.add_argument("--steps", type=int, default=15, help="timings per round (Orb)")
    ap.add_argument("--runs", type=int, default=20, help="timings (against C)")
    ap.add_argument("--rest", type=float, default=8, help="seconds before each run")
    ap.add_argument("--only", choices=["orb", "c"])
    ap.add_argument("--record", metavar="NAME")
    args = ap.parse_args()
    stay_awake()  # the programs are built first, for minutes
    base = args.base or call(["git", "describe", "--tags", "--abbrev=0"]).strip()
    WORK.mkdir(parents=True, exist_ok=True)
    call(["cargo", "build", "-q", "-p", "scepter-driver"])
    compilers = {"base": compiler_of(base), "now": ROOT / "target" / "debug" / f"scepter{SUFFIX}"}
    homes = {"base": compilers["base"].parents[2], "now": ROOT}
    pinned = {} if args.base else {w: tag for w, tag in PINNED.items() if tag != base}
    exes: dict[str, Path] = {}
    for who, compiler in compilers.items():
        for what in ORB if args.only != "c" else ():
            exes[f"orb {what} {who}"] = build(
                compiler,
                homes[who],
                program(homes[who], f"bench/phase4/{what}"),
                f"orb-{what}-{who}",
            )
        for what in BENCHMARKS if args.only != "orb" else ():
            old = who == "base" and what in pinned
            exe = compiler_of(pinned[what]) if old else compiler
            home = exe.parents[2] if old else homes[who]
            exes[f"{what} {who}"] = build(
                exe, home, program(home, f"bench/{what}"), f"{what}-{who}"
            )
    if args.only != "orb":
        for what in BENCHMARKS:
            exes[f"{what} C"] = WORK / f"{what}-c{SUFFIX}"
            flags = ["-std=c11", "-O3", "-march=native", "-ffp-contract=off"]
            libs = [] if os.name == "nt" else ["-lm"]
            source = str(BENCH / f"{what}.c")
            call([find_cc(), *flags, source, "-o", str(exes[f"{what} C"]), *libs])

    same = {
        w.removesuffix(" now")
        for w, exe in exes.items()
        if w.endswith(" now") and code(exe) == code(exes[f"{w.removesuffix(' now')} base"])
    }
    lock = alone()
    slow: list[str] = []
    text: list[str] = []
    if args.only != "c":
        compile_ = compile_works()
        text += [
            f"Against PyTorch: {args.rounds} rounds of {args.steps} timings or more, shuffled. "
            "Its attention is `F.scaled_dot_product_attention(..., is_causal=True)`."
            + ("" if compile_ else " `torch.compile` does not work on this machine."),
            "",
        ]
        for threads in map(int, args.threads.split(",")):
            found: list[str] = []
            rows = orb_rows(exes, args, threads, compile_)
            alike = {row for row in rows if f"orb {row.split('_')[0]}" in same}
            part = table(rows, "PyTorch", base, found, alike)
            text += [f"{threads} threads:", "", *part, ""]
            slow += [f"{threads} threads, {s}" for s in found]
            print("\n".join(text[-len(part) - 3 :]), flush=True)
    if args.only != "orb":
        rows = c_rows(exes, args)
        names = {w: f"{w} (against {pinned[w]})" if w in pinned else w for w in rows}
        named = {names[w]: by for w, by in rows.items()}
        part = table(named, "C", base, slow, {names[w] for w in rows if w in same})
        text += [
            f"Against C (at least {args.runs} timings each, whole programs, in random order):",
            "",
            *part,
            "",
        ]
        print("\n".join(text[-len(part) - 3 :]), flush=True)
    lock.close()
    (WORK / "last.md").write_text("\n".join(text), encoding="utf-8", newline="\n")
    if odd:
        print("a benchmark printed something unexpected:", *odd, sep="\n  ")
    if slow:
        print(f"slower than {base} by more than 5%:", *slow, sep="\n  ")
        return 1
    if odd:
        return 1
    print(f"no row with a changed program is more than 5% slower than {base}")
    if args.record:
        day = datetime.date.today().isoformat()
        intro = "Times are medians, with the fastest and slowest tenth."
        record(f"{args.record} ({day})", f"{intro}\n\n" + "\n".join(text).rstrip())
    return 0


if __name__ == "__main__":
    sys.exit(main())
