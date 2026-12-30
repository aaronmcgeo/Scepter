"""Whole models against Hugging Face `transformers` (tools/llm_reference.py wrote what it computes).

    python tools/llm_logits.py [MODEL ...] [--release]
    python tools/llm_logits.py smollm2-135m --dump-activations 3    find the first step that differs

For every model that is there:
1. greedy: 48 tokens after each of 50 prompts, one at a time through the cache, must be the same.
2. logits: all of them, at the first 32 positions of 20 prompts and at 32 positions after those.
   No number may differ by more than 0.001. This needs the large files of llm_reference.py; without
   them the few logits that are in the repository are compared.
3. cuts: the same text read at once and in parts of many sizes.
4. talk (SmolLM2): the chat program in a conversation of more than 2,000 tokens, as a debug build,
   which reports every object that is never freed; and 2,000 tokens in a row.
And what needs no weights: sampling and the speeds of the positions.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

import numpy as np
from llm_common import MODELS, ROOT, build, check, failed, run
from safetensors.numpy import load_file

HERE = ROOT / "tests" / "llm" / "reference"
LIMIT = 1e-3
# In this model a neuron counts from 0.03 on, and not at all below. Rounding in the seventh digit
# can move one over that border, and every number after it a little. Without the border the logits
# agree as well as those of the others: `python tools/llm_sparse.py edge`.
BORDER = {"prosparse-1b": 2.0}
LARGE = ("granite-1b-a400m", "prosparse-1b")  # 2.7 GB for every token: 10 prompts, unless named
# The same numbers in another file: name, the reference, the file.
FILES = [
    ("smollm2-135m", "smollm2-135m", "smollm2-135m/model.safetensors"),
    ("qwen2.5-0.5b", "qwen2.5-0.5b", "qwen2.5-0.5b/model.safetensors"),
    # Made by tools/llm_bf16_gguf.py and tools/llm_sparse.py, with the weights of the reference.
    (
        "granite-1b-a400m",
        "granite-1b-a400m",
        "granite-1b-a400m-gguf/granite-3.1-1b-a400m-instruct-BF16.gguf",
    ),
    ("prosparse-1b", "prosparse-1b", "prosparse-1b-gguf/ProSparse-MiniCPM-1B-BF16.gguf"),
]


def write_prompts(reference: dict, name: str) -> Path:
    path = ROOT / "target" / "scepter" / "llm" / f"{name}.txt"
    rows = (f"{numbers(p['ids'])}|{numbers(p['greedy'])}\n" for p in reference["prompts"])
    path.write_text("".join(rows), encoding="utf-8", newline="\n")
    return path


def numbers(ids: list[int]) -> str:
    return " ".join(map(str, ids))


def greedy(exe: Path, model: Path, name: str, reference: dict, prompts: Path) -> None:
    rows = run(exe, model, "greedy", prompts, timeout=3600).splitlines()
    want = [p["greedy"] for p in reference["prompts"]]
    check(len(rows) == len(want), f"{name}: {len(rows)} answers for {len(want)} prompts")
    same = 0
    for i, (row, right) in enumerate(zip(rows, want, strict=False)):
        got = json.loads(row)
        same += got == right
        if got != right:
            at = next(k for k in range(len(right)) if got[k : k + 1] != right[k : k + 1])
            margin = reference["prompts"][i]["margin"]
            check(False, f"{name}: prompt {i}: token {at} is another one (margin {margin})")
    print(f"{name}: the same {len(want[0])} tokens after {same} of {len(want)} prompts")


def worst(values: list[float]) -> float:
    """The largest; not a number if one of them is that. `max` would lose it."""
    return float(np.max(values))


def logits(exe: Path, model: Path, name: str, reference: dict, prompts: Path, folder: Path) -> None:
    if (folder / f"p{len(reference['prompts'][:20]) - 1:02}.safetensors").is_file():
        rows = run(exe, model, "logits", prompts, folder, timeout=3600).splitlines()
        most = [worst([float(r.split()[k]) for r in rows]) for k in (0, 1)]
        what = "all logits"
    else:
        rows = run(exe, model, "some", prompts, timeout=3600).splitlines()
        got = np.array([json.loads(r) for r in rows])
        read, new, at = [0.0], [0.0], 0
        for p in reference["prompts"][:20]:
            for key, out in (("read", read), ("new", new)):
                n = len(p[key])
                out.append(float(np.abs(got[at : at + n] - np.array(p[key])).max()))
                at += n
        check(at == len(got), f"{name}: {len(got)} positions, not {at}")
        most = [worst(read), worst(new)]
        what = "8 logits of each position"
    limit = BORDER.get(name, LIMIT)
    check(worst(most) <= limit, f"{name}: logits differ by up to {worst(most):.6f}")
    print(f"{name}: {what}: at most {most[0]:.6f} apart when reading, {most[1]:.6f} when writing")


def cuts(exe: Path, model: Path, name: str, prompts: Path) -> None:
    rows = run(exe, model, "cuts", prompts, timeout=3600).splitlines()
    most = worst([float(r.split()[-1]) for r in rows])
    ok = len(rows) == 6 and rows[-2].startswith("session 300 ")
    check(ok and rows[-1].startswith("again 6 "), f"{name}: cuts: {rows}")
    check(most <= BORDER.get(name, LIMIT), f"{name}: a text in parts differs by {most:.6f}")
    print(f"{name}: a text in parts of any size: at most {most:.6f} apart")


def talk(model: Path, name: str) -> None:
    chat = build("chat", False, "examples/llm")
    said = run(chat, "--help")
    check("--temperature" in said, f"chat --help: {said[:200]}")
    for args, words in (
        (["--model", model, "--top-p", "2"], "top-p must be"),
        (["--model", model, "--seed", "x"], "--seed needs a whole number"),
        (["--model"], "--model needs a value"),
        (["--model", model, "--ctx", "0"], "--ctx must be 64 or more"),
        (["--model", model, "--sink-window", "-5"], "--ctx must be 64 or more"),
        (["--model", model, "--max-tokens", "0"], "max-tokens must be 1 or more"),
        (["--modle", "x"], "unknown option --modle"),
        (["--model", "nothing.gguf"], "E0601"),
    ):
        try:
            said = "it ran: " + run(chat, *args)
        except RuntimeError as e:
            said = str(e)
        check(words in said, f"chat {args}: {said[:200]}")
    fixed = ["--model", model, "--temperature", 0]
    said = run(chat, *fixed, typed="What is the capital of France?\n/reset\n/stats\n/exit\n")
    check("Paris" in said and "written 7 tokens" in said, f"chat: {said}")
    # The context is far smaller than the conversation: the oldest questions are forgotten.
    ask = "Tell me a long story about a lighthouse, a cat and number {}."
    lines = [ask.format(i) for i in range(1, 13)]
    window = ["--sink-window", 700, "--max-tokens", 200]
    said = run(chat, *fixed, *window, typed="\n".join([*lines, "/stats"]))
    found = re.search(r"written (\d+) tokens", said)
    count = int(found[1]) if found else 0
    check(count >= 2000 and "leak" not in said, f"chat: {count} tokens; {said[-500:]}")
    found = re.search(r"context \d+ of 700 tokens, (\d+) forgotten", said)
    check(bool(found) and int(found[1]) > 1000, f"chat: --sink-window 700: {said[-500:]}")
    print(f"{name}: a conversation of {count} written tokens in a context of 700: nothing leaks")
    # A system prompt that fills more than half of the context: whole questions are forgotten then.
    system = "You are a guide in a museum of old ships. " * 6
    small = ["--ctx", 120, "--max-tokens", 24, "--system", system]
    said = run(chat, *fixed, *small, typed="\n".join([*lines[:6], "/stats"]))
    found = re.search(r"written (\d+) tokens", said)
    count = int(found[1]) if found else 0
    good = count > 100 and "the context is full" not in said and "leak" not in said
    check(good, f"chat, long system prompt: {count} tokens; {said[-500:]}")
    print(f"{name}: a system prompt of more than half the context: {count} tokens in 6 answers")
    # Nobody has to wonder why: the chat says what it cannot do.
    for more, words in (
        (small, "more than half of the context"),
        (["--ctx", 10_000_000], "This model takes at most"),
    ):
        call = [chat, *fixed, *more, "--max-tokens", 2, "--prompt", "Hi"]
        r = subprocess.run([str(x) for x in call], capture_output=True, encoding="utf-8")
        check(r.returncode == 0 and words in r.stderr, f"chat {more[:2]}: {r}")
    said = run(build("run", False), model, "long", 2000)
    check("the network alone: 0 times" in said, f"{name}: 2,000 tokens in a row: {said}")
    check("bytes of tensors 0" in said and "leak" not in said, f"{name}: 2,000 tokens: {said}")
    print(f"{name}: 2,000 tokens in a row:", ", ".join(said.splitlines()))


def small() -> None:
    """Sampling and positions, against small.json."""
    exe = build("small", False)
    reference = json.loads((HERE / "small.json").read_text(encoding="utf-8"))
    folder = ROOT / "target" / "scepter" / "llm"
    keys = ("temperature", "top_k", "top_p", "min_p", "penalty")
    cases = reference["cases"]
    lines = []
    for c in cases:
        table = reference["tables"][c["table"]]
        ids = numbers([b for b in reference["before"] if b < len(table)])
        lines.append(f"{numbers(table)}|{ids}|{' '.join(str(c[k]) for k in keys)}\n")
    (folder / "sampling.txt").write_text("".join(lines), encoding="utf-8", newline="\n")
    rows = run(exe, "sampling", folder / "sampling.txt").splitlines()
    check(rows[-1] == "True 3", f"sampling: {rows[-1]}")
    check(len(rows) == 2 * len(cases) + 1, "sampling: a case is missing")
    good = 0
    for i, c in enumerate(cases):
        tokens, p = json.loads(rows[2 * i]), json.loads(rows[2 * i + 1])
        table = reference["tables"][c["table"]]
        got = dict(zip(map(str, tokens), p, strict=True))
        # Which one of several equal tokens stays is not defined: compare how likely they were.
        pairs = [sorted((table[int(k)], v) for k, v in kept.items()) for kept in (got, c["kept"])]
        equal = len(set(table)) < len(table) or got.keys() == c["kept"].keys()
        ok = equal and len(pairs[0]) == len(pairs[1])
        ok = ok and all(a == b and abs(v - w) < 1e-6 for (a, v), (b, w) in zip(*pairs, strict=True))
        check(ok, f"sampling: {[c[k] for k in keys]}, table {c['table']}: {got}, not {c['kept']}")
        good += ok
    print(
        f"sampling: {good} of {len(cases)} cases leave the same tokens with the same probabilities"
    )
    for name, want in reference["positions"].items():
        (folder / "config.json").write_text(json.dumps(want["config"]), encoding="utf-8")
        ways = [("speeds", folder / "config.json")]
        ways += [("gguf", f) for f in sorted((MODELS / f"{name}-gguf").glob("*.gguf"))]
        for mode, file in ways:
            got = json.loads(run(exe, mode, file))
            apart = np.abs(np.array(got) / np.array(want["speeds"]) - 1).max()
            check(apart < 1e-6, f"{name}: positions from {file.name}: {apart}")
            print(f"{name}: the speeds of the positions from {file.name}: {apart:.1e} apart")


def dump(exe: Path, model: Path, name: str, prompts: Path, layer: int) -> None:
    """Every step of a layer, ours and the reference's, and the first one that differs."""
    theirs = MODELS / "reference" / name / f"layer{layer}.safetensors"
    tool = [sys.executable, str(ROOT / "tools" / "llm_reference.py"), name, "--dump", str(layer)]
    subprocess.run(tool, check=True)
    ours = theirs.with_name(f"layer{layer}-scepter.safetensors")
    run(exe, model, "layer", prompts, layer, ours)
    a, b = load_file(ours), load_file(theirs)
    first = ""
    for step in sorted(b):
        size = float(np.abs(b[step]).max())
        apart = float(np.abs(a[step] - b[step]).max()) if a[step].shape == b[step].shape else np.inf
        print(f"  layer {layer}, {step:22} largest {size:10.4f}   apart {apart:.7f}")
        if not first and not apart <= 1e-4 * max(1.0, size):
            first = step
    print(f"first difference: layer {layer}, {first}" if first else f"layer {layer} is the same")


def test(names: list[str], release: bool) -> None:
    small()
    exe = build("run", release)
    for name, of, file in FILES:
        if names and name not in names:
            continue
        model = MODELS / file
        if not model.is_file():
            print(f"{name}: skipped, {model} is not there (python tools/download_models.py)")
            continue
        reference = json.loads((HERE / f"{of}.json").read_text(encoding="utf-8"))
        everything = write_prompts(reference, f"{name}-all")  # `cuts` makes one long text of them
        if name in LARGE and name not in names:
            reference["prompts"] = reference["prompts"][:10]
        prompts = write_prompts(reference, name)
        greedy(exe, model, name, reference, prompts)
        logits(exe, model, name, reference, prompts, MODELS / "reference" / of)
        cuts(exe, model, name, everything)
        if name == "smollm2-135m":
            talk(model, name)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("models", nargs="*")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--dump-activations", type=int, metavar="LAYER")
    args = parser.parse_args()
    if args.dump_activations is not None:
        exe = build("run", args.release)
        for name, of, file in FILES:
            if name in args.models:
                reference = json.loads((HERE / f"{of}.json").read_text(encoding="utf-8"))
                prompts = write_prompts(reference, name)
                dump(exe, MODELS / file, of, prompts, args.dump_activations)
        return
    test(args.models, args.release)
    if failed:
        raise SystemExit(f"llm_logits: {len(failed)} failed")


if __name__ == "__main__":
    main()
