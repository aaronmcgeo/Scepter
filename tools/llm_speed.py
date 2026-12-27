"""How fast whole models read and write, in Scepter, PyTorch (`transformers`) and llama.cpp.

    python tools/llm_speed.py race [MODEL ...] [--engines NAMES] [--threads 4,4]
    python tools/llm_speed.py read [MODEL ...] [--engines NAMES] [--lengths 38,512,2048]
    python tools/llm_speed.py tune [MODEL ...] [--engines NAMES] [--counts 1,2,3,4,5,6,8]

Engines: scepter, llama, official or torch, and the format: bf16, f32 (only torch), q8 (Q8_0; for
torch: its dynamic quantization to 8 bits, with one scale for a whole matrix),
q4 (Q4_K_M), q40 (Q4_0); for example scepter-q8. `llama` is llama.cpp built from source for this
processor (docs/llm/speed.md says how), in LLAMA_CPP or ../scepter-tools/llama.cpp/build-native/bin;
`official` is its published build, in ../scepter-tools/llama.cpp/b<number>/bin. They are only
started, never linked.

`--threads READ,WRITE`: how many threads read the prompt, and how many write the answer. `tune`
tries the counts for both and names the best of each. `--turns` and `--runs` say how often. `read`
takes prompts of several lengths, and only reads them.

Every turn starts each engine as a program of its own, in a new order. It opens the model, reads and
writes once to warm up, and then `runs` times on the clock. "Reading" is a prompt of 38 tokens,
"writing" the 99 steps after it. Scepter and PyTorch get the same tokens; llama-bench makes up its
own, which takes the same work. All of them compute what follows the last token of the prompt, and
nothing for the others (llama.cpp: `output = i == n_tokens - 1` in common_batch_get_one).
Shown are the median and the range of all timed runs.

The limits are measured too (bench/llm/limits.c). Writing is limited by the memory: every token
reads all matrices once, and GB/s counts those bytes and nothing else. Reading is limited by the
processor: GFLOP/s counts a multiplication and an addition for each weight and token, and nothing
else. So both are a little lower than what the machine really does. "First token" is how long the
prompt takes, "memory" the most that the program had in RAM, with the pages of the model file. "GHz"
is the clock of one core right after each turn. Use mains power and leave the laptop alone.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import os
import random
import statistics
import subprocess
import sys
import time
from collections.abc import Sequence
from pathlib import Path

import numpy as np
import psutil
from gguf import GGUFReader
from llm_common import EXE, MODELS, ROOT, build

READ, WRITE = 38, 100
FILES = {
    "smollm2-135m": {
        "bf16": "smollm2-135m/model.safetensors",
        "gguf-bf16": "smollm2-135m-gguf/SmolLM2-135M-Instruct-BF16.gguf",
        "q8": "smollm2-135m-gguf/SmolLM2-135M-Instruct-Q8_0.gguf",
        "q4": "smollm2-135m-gguf/SmolLM2-135M-Instruct-Q4_K_M.gguf",
        "q40": "smollm2-135m-gguf/SmolLM2-135M-Instruct-Q4_0.gguf",
    },
    "qwen2.5-0.5b": {
        "bf16": "qwen2.5-0.5b/model.safetensors",
        "gguf-bf16": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-BF16.gguf",
        "q8": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q8_0.gguf",
        "q4": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q4_k_m.gguf",
    },
    "llama-3.2-1b": {"q4": "llama-3.2-1b-gguf/Llama-3.2-1B-Instruct-Q4_K_M.gguf"},
    "llama-3.2-3b": {"q4": "llama-3.2-3b-gguf/Llama-3.2-3B-Instruct-Q4_K_M.gguf"},
    "granite-1b-a400m": {"q4": "granite-1b-a400m-gguf/granite-3.1-1b-a400m-instruct-Q4_K_M.gguf"},
}
NAMES = {
    "scepter": "Scepter",
    "torch": "PyTorch",
    "llama": "llama.cpp, native",
    "official": "llama.cpp, official",
}
Runs = tuple[list[float], list[float]]  # tokens per second: reading, writing
most_memory: dict[tuple[str, str], int] = {}  # model, engine: bytes in RAM, with mapped files


def prompt(turn: int) -> list[int]:
    """The same as in tests/llm/speed.scep."""
    return [(i * 7919 + turn * 104729 + 11) % 40000 for i in range(READ)]


def on_battery() -> bool:
    battery = psutil.sensors_battery()
    return battery is not None and not battery.power_plugged


def stay_awake() -> None:
    """Windows would turn the screen off, and slow everything down that runs then."""
    if os.name == "nt":
        import ctypes

        ctypes.windll.kernel32.SetThreadExecutionState(0x80000003)


def torch_run(model: str, threads: tuple[int, int], rounds: int, dtype: str) -> None:
    """One turn of PyTorch; prints what tests/llm/speed.scep prints."""
    import torch
    import transformers

    torch.set_grad_enabled(False)
    kind = {"f32": torch.float32, "bf16": torch.bfloat16, "q8": torch.float32}[dtype]
    start = time.perf_counter()
    m = transformers.AutoModelForCausalLM.from_pretrained(MODELS / model, dtype=kind).eval()
    if dtype == "q8":  # PyTorch's own way to whole numbers of 8 bits on a CPU
        m = torch.ao.quantization.quantize_dynamic(m, {torch.nn.Linear}, dtype=torch.qint8)
    print("open", (time.perf_counter() - start) * 1000)
    for turn in range(rounds):
        ids = torch.tensor([prompt(turn)])
        torch.set_num_threads(threads[0])
        start = time.perf_counter()
        # Like the others: logits only for the last position.
        out = m(ids, use_cache=True, logits_to_keep=1)
        token = out.logits[0, -1].argmax()
        read = time.perf_counter()
        torch.set_num_threads(threads[1])
        begin = time.perf_counter()
        for _ in range(WRITE - 1):
            out = m(token.view(1, 1), past_key_values=out.past_key_values, use_cache=True)
            token = out.logits[0, -1].argmax()
        end = time.perf_counter()
        ms = (read - start) * 1000
        print(ms, 1000 * READ / ms, (WRITE - 1) / (end - begin))
    memory = psutil.Process().memory_info()
    peak = getattr(memory, "peak_wset", memory.rss)  # only Windows has the peak
    print("memory", peak // 1000000)


def llama_folder(who: str = "llama") -> Path:
    if who == "llama" and "LLAMA_CPP" in os.environ:
        return Path(os.environ["LLAMA_CPP"])
    name = "build-native/bin" if who == "llama" else "b[0-9]*/bin"
    found = sorted((ROOT.parent / "scepter-tools" / "llama.cpp").glob(name))
    if not found:
        raise SystemExit("llama.cpp is not there: set LLAMA_CPP to the folder of llama-bench")
    return found[-1]


def path_of(model: str, engine: str) -> Path:
    who, kind = engine.split("-")
    kind = "gguf-bf16" if who != "scepter" and kind == "bf16" else kind
    return MODELS / FILES[model].get(kind, "missing")


def output(cmd: Sequence[object], who: tuple[str, str]) -> str:
    """What a program prints; how much memory it had at most goes to `most_memory`."""
    p = subprocess.Popen(
        [*map(str, cmd)], text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE
    )
    seen = psutil.Process(p.pid)
    while True:
        try:
            out, err = p.communicate(timeout=0.05)
            break
        except subprocess.TimeoutExpired:
            with contextlib.suppress(psutil.Error):
                now = seen.memory_info()
                most_memory[who] = max(most_memory.get(who, 0), getattr(now, "peak_wset", now.rss))
    if p.returncode != 0:
        raise RuntimeError(f"{cmd[0]}: exit code {p.returncode}: {err[-500:]}")
    return out


def once(
    model: str, engine: str, threads: tuple[int, int], runs: int, write: int, length: int = READ
) -> Runs:
    """One turn: the timed runs of one engine. On battery a laptop is up to three times slower, so
    what was measured there does not count."""
    while True:
        while on_battery():
            print("on battery: waiting for the charger", file=sys.stderr, flush=True)
            time.sleep(20)
        got = one_turn(model, engine, threads, runs, write, length)
        if not on_battery():
            clock((model, engine))
            return got


def one_turn(
    model: str, engine: str, threads: tuple[int, int], runs: int, write: int, length: int
) -> Runs:
    who, kind = engine.split("-")
    if who in ("llama", "official"):
        cmd = [llama_folder(who) / f"llama-bench{EXE}", "-m", path_of(model, engine), "-r", runs]
        cmd += ["-o", "json"]
        both = []
        for t, what in (
            (threads[0], ["-p", length, "-n", 0]),
            (threads[1], ["-p", 0, "-n", write - 1, "-d", length]),
        ):
            if write < 2 and len(both) == 1:
                return both[0], []
            out = output([*cmd, "-t", t, *what], (model, engine))
            both.append([float(v) for v in json.loads(out)[0]["samples_ts"]])
        return both[0], both[1]
    if who == "scepter":
        exe = ROOT / "target" / "scepter" / "llm" / f"speed{EXE}"
        cmd = [exe, path_of(model, engine), threads[0], length, write, runs + 1, threads[1]]
    else:
        cmd = [sys.executable, __file__, "race", model, "--torch", kind]
        cmd += ["--threads", f"{threads[0]},{threads[1]}", "--runs", runs]
    _open, _warm, *timed, memory = output(cmd, (model, engine)).splitlines()
    most_memory[model, engine] = int(memory.split()[1]) * 1000000  # it knows best itself
    rows = [[float(v) for v in line.split()] for line in timed]
    return [row[1] for row in rows], [row[2] for row in rows]


def work(model: str, engine: str, length: int = READ) -> tuple[float, float]:
    """GB that writing a token reads, and GFLOP that reading a token of a prompt takes."""
    kind = engine.split("-")[1]
    # The shapes are the same in every file of a model, so any will do for bf16 and f32.
    kinds = [kind] if kind[0] == "q" else ["gguf-bf16", "q8", "q4"]
    file = next(f for f in (MODELS / FILES[model][k] for k in kinds) if f.is_file())
    size = numbers = last = 0
    reader = GGUFReader(file)
    names = {t.name for t in reader.tensors}
    arch = str(reader.fields["general.architecture"].contents())
    part = 1.0  # of the experts, for every token
    if f"{arch}.expert_count" in reader.fields:
        used, there = (
            reader.fields[f"{arch}.expert_{k}"].contents() for k in ("used_count", "count")
        )
        part = used / there
    for t in reader.tensors:
        if len(t.shape) < 2:
            continue
        share = part if "_exps" in t.name else 1.0
        count = int(np.prod(t.shape) * share)
        head = t.name == ("output.weight" if "output.weight" in names else "token_embd.weight")
        if t.name == "token_embd.weight" and not head:
            continue  # only one row of it is read
        size += int(t.n_bytes * share) if kind[0] == "q" else count * {"f32": 4, "bf16": 2}[kind]
        numbers += 0 if head else count
        last += count if head else 0
    return size / 1e9, 2 * (numbers + last / length) / 1e9


clocks: dict[tuple[str, str], list[float]] = {}  # model, engine: GHz right after each turn


def clock(who: tuple[str, str]) -> None:
    """Notes how fast the processor runs now (bench/llm/clock.c): hot or on battery it is slower."""
    exe = ROOT / "target" / "scepter" / "llm" / f"clock{EXE}"
    if who not in clocks and not clocks:
        source = str(ROOT / "bench" / "llm" / "clock.c")
        subprocess.run(["clang", "-O2", source, "-o", str(exe)], check=True)
    out = subprocess.run([str(exe)], capture_output=True, text=True, check=True).stdout
    clocks.setdefault(who, []).append(float(out))


def ghz(who: tuple[str, str]) -> str:
    seen = clocks[who]
    return f"{statistics.median(seen):.1f} ({min(seen):.1f} to {max(seen):.1f})"


def limits() -> tuple[float, float]:
    """The most that this machine reads (GB/s) and computes (GFLOP/s), with any threads."""
    exe = ROOT / "target" / "scepter" / "llm" / f"limits{EXE}"
    source = ROOT / "bench" / "llm" / "limits.c"
    flags = ["-O3", "-march=native", "-pthread"]
    subprocess.run(["clang", *flags, str(source), "-o", str(exe)], check=True)
    out = "".join(
        subprocess.run([str(exe)], capture_output=True, text=True, check=True).stdout
        for _ in range(2)
    )
    rows = [[float(v) for v in line.split()] for line in out.splitlines()]
    return max(r[1] for r in rows), max(r[2] for r in rows)


def others(when: str) -> None:
    """How busy other programs keep the processor: a race means nothing next to a video."""
    before = {}
    for p in psutil.process_iter():
        if p.pid > 4:
            with contextlib.suppress(psutil.Error):  # it may just have ended
                before[p.pid] = sum(p.cpu_times()[:2])
    time.sleep(10)
    used: dict[str, float] = {}
    for p in psutil.process_iter(["name"]):
        if p.pid in before and p.pid != os.getpid():
            with contextlib.suppress(psutil.Error):
                used[p.name()] = used.get(p.name(), 0) + sum(p.cpu_times()[:2]) - before[p.pid]
    top = sorted(used.items(), key=lambda x: -x[1])[:3]
    names = ", ".join(f"{n} {10 * v:.0f}%" for n, v in top if v > 0.1)
    busy = 10 * sum(used.values())
    print(f"Other programs {when}: {busy:.0f}% of one core ({names})\n", flush=True)


def shown(values: list[float]) -> str:
    middle = statistics.median(values)
    digits = 0 if middle >= 100 else 1
    return f"{middle:.{digits}f} ({min(values):.{digits}f} to {max(values):.{digits}f})"


def race(args: argparse.Namespace) -> None:
    others("before")
    gb, gflop = limits()
    count = args.turns * args.runs
    print(f"Limits: {gb:.1f} GB/s, {gflop:.0f} GFLOP/s. {count} timed runs each, median (range).")
    print(f"Threads: {args.threads[0]} for reading, {args.threads[1]} for writing.\n")
    print("| Model | Engine | Writing, tokens/s | GB/s | of the memory ", end="")
    print("| Reading, tokens/s | GFLOP/s | of the peak | First token, ms | Memory, MB | GHz |")
    print("|" + " --- |" * 11, flush=True)
    for model in args.models:
        engines = [e for e in args.engines if e[:5] == "torch" or path_of(model, e).is_file()]
        got: dict[str, Runs] = {e: ([], []) for e in engines}
        for _ in range(args.turns):
            for e in random.sample(engines, len(engines)):
                read, write = once(model, e, args.threads, args.runs, WRITE)
                got[e][0].extend(read)
                got[e][1].extend(write)
                time.sleep(2)
        for e in engines:
            read, write = got[e]
            size, flop = work(model, e)
            a, b = statistics.median(write) * size, statistics.median(read) * flop
            who, kind = e.split("-")
            cells = [
                model,
                f"{NAMES[who]}, {kind}",
                shown(write),
                f"{a:.1f}",
                f"{100 * a / gb:.0f}%",
            ]
            cells += [shown(read), f"{b:.0f}", f"{100 * b / gflop:.0f}%"]
            cells += [f"{1000 * READ / statistics.median(read):.0f}"]
            cells += [f"{most_memory.get((model, e), 0) / 1e6:.0f}", ghz((model, e))]
            print("| " + " | ".join(cells) + " |", flush=True)


def read_long(args: argparse.Namespace) -> None:
    """Prompts of several lengths, only read."""
    others("before")
    _, gflop = limits()
    count = args.turns * args.runs
    print(f"Peak: {gflop:.0f} GFLOP/s. {count} timed runs each, median (range).")
    print(f"{args.threads[0]} threads. Tokens per second, and the part of the peak.\n")
    print("| Model | Engine | " + " | ".join(f"{n} tokens" for n in args.lengths) + " |")
    print("| --- | --- |" + " --- |" * len(args.lengths), flush=True)
    for model in args.models:
        engines = [e for e in args.engines if path_of(model, e).is_file()]
        got: dict[tuple[str, int], list[float]] = {
            (e, n): [] for e in engines for n in args.lengths
        }
        for _ in range(args.turns):
            for e, n in random.sample(list(got), len(got)):
                got[e, n].extend(once(model, e, args.threads, args.runs, 1, n)[0])
                time.sleep(1)
        for e in engines:
            who, kind = e.split("-")
            cells = [model, f"{NAMES[who]}, {kind}"]
            for n in args.lengths:
                part = statistics.median(got[e, n]) * work(model, e, n)[1] / gflop
                cells.append(f"{shown(got[e, n])}, {100 * part:.0f}%")
            print("| " + " | ".join(cells) + " |", flush=True)


def tune(args: argparse.Namespace) -> None:
    print(f"{args.turns * args.runs} timed runs each, tokens per second, median.\n")
    print("| Model | Engine | | " + " | ".join(map(str, args.counts)) + " | Best |")
    print("| --- | --- | --- |" + " --- |" * (len(args.counts) + 1), flush=True)
    for model in args.models:
        for e in args.engines:
            if e[:5] != "torch" and not path_of(model, e).is_file():
                continue
            got: dict[int, Runs] = {c: ([], []) for c in args.counts}
            for _ in range(args.turns):
                for c in random.sample(args.counts, len(args.counts)):
                    read, write = once(model, e, (c, c), args.runs, 41)
                    got[c][0].extend(read)
                    got[c][1].extend(write)
                    time.sleep(1)
            who, kind = e.split("-")
            for k, what in enumerate(("reading", "writing")):
                medians = {c: statistics.median(got[c][k]) for c in args.counts}
                best = max(medians, key=lambda c: medians[c])
                cells = [
                    f"{medians[c]:.0f}" if k == 0 else f"{medians[c]:.1f}" for c in args.counts
                ]
                row = [model, f"{NAMES[who]}, {kind}", what, *cells, f"**{best}**"]
                print("| " + " | ".join(row) + " |", flush=True)


def main() -> None:
    def numbers(text: str) -> tuple[int, ...]:
        return tuple(map(int, text.split(",")))

    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["race", "read", "tune"])
    ap.add_argument("models", nargs="*", default=list(FILES))
    ap.add_argument("--engines", type=lambda s: s.split(","))
    ap.add_argument("--threads", type=numbers, default=(4, 4))
    ap.add_argument("--counts", type=numbers, default=(1, 2, 3, 4, 5, 6, 8))
    ap.add_argument("--lengths", type=numbers, default=(38, 512, 2048))
    ap.add_argument("--turns", type=int, default=5)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--torch", help=argparse.SUPPRESS)
    args = ap.parse_args()
    if args.torch:
        torch_run(args.models[0], args.threads, args.runs + 1, args.torch)
        return
    build("speed", True)
    stay_awake()
    if args.what == "tune":
        args.engines = args.engines or ["scepter-bf16"]
        tune(args)
        return
    if args.what == "read":
        args.engines = args.engines or ["scepter-q8", "llama-q8", "scepter-q4", "llama-q4"]
        read_long(args)
        others("after")
        return
    args.engines = args.engines or ["scepter-bf16", "llama-bf16", "torch-f32", "torch-bf16"]
    race(args)
    others("after")


if __name__ == "__main__":
    main()
