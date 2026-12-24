"""How fast whole models read and write, in Scepter, PyTorch (`transformers`) and llama.cpp.

    python tools/llm_speed.py race [MODEL ...] [--engines NAMES] [--threads 4,4]
    python tools/llm_speed.py tune [MODEL ...] [--engines NAMES] [--counts 1,2,3,4,5,6,8]

Engines: scepter-bf16, scepter-q8, torch-f32, torch-bf16, llama-bf16, llama-q8. llama.cpp is looked
for in LLAMA_CPP or in ../scepter-tools/llama.cpp/*/bin; it is only started, never linked.

`--threads READ,WRITE`: how many threads read the prompt, and how many write the answer. `tune`
tries the counts for both and names the best of each. `--turns` and `--runs` say how often.

Every turn starts each engine as a program of its own, in a new order. It opens the model, reads and
writes once to warm up, and then `runs` times on the clock. "Reading" is a prompt of 38 tokens,
"writing" the 99 steps after it. Scepter and PyTorch get the same tokens; llama-bench makes up its
own, which takes the same work. Shown are the median and the range of all timed runs.

The limits are measured too (bench/llm/limits.c). Writing is limited by the memory: every token
reads all matrices once, and GB/s counts those bytes and nothing else. Reading is limited by the
processor: GFLOP/s counts a multiplication and an addition for each weight and token, and nothing
else. So both are a little lower than what the machine really does. Use mains power and leave the
laptop alone.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import statistics
import subprocess
import sys
import time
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
    },
    "qwen2.5-0.5b": {
        "bf16": "qwen2.5-0.5b/model.safetensors",
        "gguf-bf16": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-BF16.gguf",
        "q8": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q8_0.gguf",
    },
}
NAMES = {"scepter": "Scepter", "torch": "PyTorch", "llama": "llama.cpp"}
Runs = tuple[list[float], list[float]]  # tokens per second: reading, writing


def prompt(turn: int) -> list[int]:
    """The same as in tests/llm/speed.scep."""
    return [(i * 7919 + turn * 104729 + 11) % 40000 for i in range(READ)]


def torch_run(model: str, threads: tuple[int, int], rounds: int, dtype: str) -> None:
    """One turn of PyTorch; prints what tests/llm/speed.scep prints."""
    import torch
    import transformers

    torch.set_grad_enabled(False)
    kind = {"f32": torch.float32, "bf16": torch.bfloat16}[dtype]
    start = time.perf_counter()
    m = transformers.AutoModelForCausalLM.from_pretrained(MODELS / model, dtype=kind).eval()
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


def llama_folder() -> Path:
    if "LLAMA_CPP" in os.environ:
        return Path(os.environ["LLAMA_CPP"])
    found = sorted((ROOT.parent / "scepter-tools" / "llama.cpp").glob("*/bin"))
    if not found:
        raise SystemExit("llama.cpp is not there: set LLAMA_CPP to the folder of llama-bench")
    return found[-1]


def path_of(model: str, engine: str) -> Path:
    who, kind = engine.split("-")
    return MODELS / FILES[model]["gguf-bf16" if (who, kind) == ("llama", "bf16") else kind]


def once(model: str, engine: str, threads: tuple[int, int], runs: int, write: int) -> Runs:
    """One turn: the timed runs of one engine."""
    who, kind = engine.split("-")
    if who == "llama":
        cmd = [llama_folder() / f"llama-bench{EXE}", "-m", path_of(model, engine), "-r", runs]
        cmd += ["-o", "json"]
        both = []
        for t, what in (
            (threads[0], ["-p", READ, "-n", 0]),
            (threads[1], ["-p", 0, "-n", write - 1, "-d", READ]),
        ):
            r = subprocess.run(
                [*map(str, [*cmd, "-t", t, *what])], capture_output=True, text=True, check=True
            )
            both.append([float(v) for v in json.loads(r.stdout)[0]["samples_ts"]])
        return both[0], both[1]
    if who == "scepter":
        exe = ROOT / ".scepter-build" / "llm" / f"speed{EXE}"
        cmd = [exe, path_of(model, engine), threads[0], READ, write, runs + 1, threads[1]]
    else:
        cmd = [sys.executable, __file__, "race", model, "--torch", kind]
        cmd += ["--threads", f"{threads[0]},{threads[1]}", "--runs", runs]
    r = subprocess.run([*map(str, cmd)], capture_output=True, text=True, check=True)
    _open, _warm, *timed, _memory = r.stdout.splitlines()
    rows = [[float(v) for v in line.split()] for line in timed]
    return [row[1] for row in rows], [row[2] for row in rows]


def work(model: str, engine: str) -> tuple[float, float]:
    """GB that writing a token reads, and GFLOP that reading a token of a prompt takes."""
    kind = engine.split("-")[1]
    file = MODELS / FILES[model]["q8" if kind == "q8" else "gguf-bf16"]
    size = numbers = last = 0
    names = {t.name for t in GGUFReader(file).tensors}
    for t in GGUFReader(file).tensors:
        if len(t.shape) < 2:
            continue
        count = int(np.prod(t.shape))
        head = t.name == ("output.weight" if "output.weight" in names else "token_embd.weight")
        if t.name == "token_embd.weight" and not head:
            continue  # only one row of it is read
        size += 2 * count if kind == "f32" else 0
        size += int(t.n_bytes)
        numbers += 0 if head else count
        last += count if head else 0
    return size / 1e9, 2 * (numbers + last / READ) / 1e9


def limits() -> tuple[float, float]:
    """The most that this machine reads (GB/s) and computes (GFLOP/s), with any threads."""
    exe = ROOT / ".scepter-build" / "llm" / f"limits{EXE}"
    source = ROOT / "bench" / "llm" / "limits.c"
    flags = ["-O3", "-march=native", "-pthread"]
    subprocess.run(["clang", *flags, str(source), "-o", str(exe)], check=True)
    out = "".join(
        subprocess.run([str(exe)], capture_output=True, text=True, check=True).stdout
        for _ in range(2)
    )
    rows = [[float(v) for v in line.split()] for line in out.splitlines()]
    return max(r[1] for r in rows), max(r[2] for r in rows)


def shown(values: list[float]) -> str:
    middle = statistics.median(values)
    digits = 0 if middle >= 100 else 1
    return f"{middle:.{digits}f} ({min(values):.{digits}f} to {max(values):.{digits}f})"


def race(args: argparse.Namespace) -> None:
    gb, gflop = limits()
    count = args.turns * args.runs
    print(f"Limits: {gb:.1f} GB/s, {gflop:.0f} GFLOP/s. {count} timed runs each, median (range).")
    print(f"Threads: {args.threads[0]} for reading, {args.threads[1]} for writing.\n")
    print("| Model | Engine | Writing, tokens/s | GB/s | of the memory ", end="")
    print("| Reading, tokens/s | GFLOP/s | of the peak |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- |", flush=True)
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
    ap.add_argument("what", choices=["race", "tune"])
    ap.add_argument("models", nargs="*", default=list(FILES))
    ap.add_argument("--engines", type=lambda s: s.split(","))
    ap.add_argument("--threads", type=numbers, default=(4, 4))
    ap.add_argument("--counts", type=numbers, default=(1, 2, 3, 4, 5, 6, 8))
    ap.add_argument("--turns", type=int, default=5)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--torch", help=argparse.SUPPRESS)
    args = ap.parse_args()
    if args.torch:
        torch_run(args.models[0], args.threads, args.runs + 1, args.torch)
        return
    build("speed", True)
    if args.what == "tune":
        args.engines = args.engines or ["scepter-bf16"]
        tune(args)
        return
    args.engines = args.engines or ["scepter-bf16", "llama-bf16", "torch-f32", "torch-bf16"]
    race(args)


if __name__ == "__main__":
    main()
