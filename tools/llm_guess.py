"""Guessing ahead and early exit in orb.llm (docs/llm/speculative.md, docs/llm/early-exit.md).

test:   with guesses, the text is the same as without, whoever guesses and however badly: very small
        models made here, and the pairs of PAIRS that are there, with 50 prompts. Sampled text is
        distributed as without guesses.
speed:  how much faster it is, and how often a guess is right: 50 prompts, with and without guesses
        taking turns.
exit:   early exit: the speed, how many words are those that the whole model would choose, and the
        perplexity of the text by the whole model.

Usage: python tools/llm_guess.py test|speed|exit [--count N] [--prompts N] [--temperature T]
"""

from __future__ import annotations

import argparse
import json
import os
import random
import statistics
import sys
import tempfile
from pathlib import Path

import llm_tiny
import llm_tokens
from llm_common import MODELS, ROOT, build, check, failed, run

SMOL = "SmolLM2-{}-Instruct-{}.gguf"
# Name, the model that checks, the one that guesses, whose prompts.
PAIRS = [
    ("SmolLM2 360M, Q8_0", "smollm2-360m-gguf/" + SMOL.format("360M", "Q8_0"), "smollm2-135m"),
    ("SmolLM2 1.7B, Q4_K_M", "smollm2-1.7b-gguf/" + SMOL.format("1.7B", "Q4_K_M"), "smollm2-135m"),
    ("Qwen2.5 1.5B, Q4_K_M", "qwen2.5-1.5b-gguf/qwen2.5-1.5b-instruct-q4_k_m.gguf", "qwen2.5-0.5b"),
]
SMALL = {
    "smollm2-135m": "smollm2-135m-gguf/" + SMOL.format("135M", "Q4_K_M"),
    "qwen2.5-0.5b": "qwen2.5-0.5b-gguf/qwen2.5-0.5b-instruct-q4_k_m.gguf",
}


def prompts_of(name: str, count: int, tmp: Path) -> Path:
    file = ROOT / "tests" / "llm" / "reference" / f"{name}.json"
    rows = json.loads(file.read_text(encoding="utf-8"))["prompts"][:count]
    path = tmp / f"{name}-{count}.txt"
    text = "".join(" ".join(map(str, p["ids"])) + "|\n" for p in rows)
    path.write_text(text, encoding="utf-8", newline="\n")
    return path


def chi2(a: dict[int, int], b: dict[int, int]) -> tuple[float, int]:
    """How different two counts of the same number of draws are, and the degrees of freedom."""
    keys = [k for k in a.keys() | b.keys() if a.get(k, 0) + b.get(k, 0) >= 10]
    total = sum((a.get(k, 0) - b.get(k, 0)) ** 2 / (a.get(k, 0) + b.get(k, 0)) for k in keys)
    return total, max(len(keys) - 1, 1)


def small(exe: Path, tmp: Path) -> None:
    """Models with random weights: somebody else, the same one, and a part of it guess."""
    cases = llm_tokens.texts()[:500]
    for arch, rules in (("llama", "llama-bpe"), ("qwen2", "qwen2")):
        tokenizer = llm_tokens.small_tokenizer(rules, cases)
        j = json.loads(tokenizer)
        vocab = len(set(j["model"]["vocab"].values()) | {a["id"] for a in j["added_tokens"]})
        big, other = tmp / f"{arch}-1", tmp / f"{arch}-2"
        llm_tiny.Tiny(arch, vocab, 1).save(big, tokenizer, rules)
        llm_tiny.Tiny(arch, vocab, 2).save(other, tokenizer, rules)
        rng = random.Random(3)
        path = tmp / "prompts.txt"
        lengths = (1, 2, 7, 8, 9, 30, 100)
        rows = [" ".join(str(rng.randrange(vocab)) for _ in range(n)) + "|\n" for n in lengths]
        path.write_text("".join(rows), encoding="utf-8", newline="\n")
        for file in ("model.gguf", "model.safetensors"):
            for who in ("self", "thin:2:0", other / file):
                out = run(exe, "same", big / file, who, path, 40).split()
                ok = out[:4] == ["same", str(len(lengths)), "of", str(len(lengths))]
                check(ok, f"guess: {arch}, {file} by {who}: {' '.join(out)[:300]}")
                # Without guesses, or without wrong ones, this would prove nothing.
                guessed, right = int(out[5]), int(out[7])
                enough = (
                    right == guessed > 50 if who == "self" else guessed > 50 and right < guessed
                )
                check(enough, f"guess: {arch} by {who}: {right} of {guessed} right")
        # Half of the network draws what the whole one sometimes takes, and sometimes does not.
        out = run(exe, "drawn", big / "model.gguf", "thin:2:0", path, 4000)
        counts = [
            {int(k): int(v) for k, v in (line.split() for line in part.split("\n") if line)}
            for part in out.replace("\r", "").split("-\n")[:2]
        ]
        value, free = chi2(*counts)
        words = out.split()
        guessed, right = int(words[-3]), int(words[-1])
        check(0 < right < guessed, f"guess: {arch}: drawn: {right} of {guessed} right")
        # Six standard deviations: it never fails by accident, and the seeds are fixed anyway.
        check(value < free + 6 * (2 * free) ** 0.5, f"guess: {arch}: drawn {value} for {free}")
        try:
            said = run(exe, "same", big / "model.gguf", tmp / "llama-1" / "model.gguf", path, 4)
        except RuntimeError as e:
            said = str(e)
        if arch == "qwen2":
            check("E0609" in said, f"guess: another vocabulary: {said[:200]}")
    print("guess: Llama and Qwen2 with random weights, by three guessers: the same text, and")
    print(
        f"       sampled text is distributed as without them ({right} of {guessed} right,", end=""
    )
    print(f" chi2 {value:.0f} for {free})")


def rule(exe: Path) -> None:
    draws = 1_000_000
    count = json.loads(run(exe, "rule", draws))
    want = {4: 0.4, 7: 0.3, 1: 0.2, 9: 0.1}
    for token, n in enumerate(count):
        p = want.get(token, 0.0)
        limit = 6 * (draws * p * (1 - p)) ** 0.5
        check(abs(n - draws * p) <= limit, f"guess: token {token} came {n} times, not {draws * p}")
    print(f"guess: the rule for sampled text: {draws} draws have the right distribution")


def real(exe: Path, tmp: Path, count: int, number: int, pairs: int) -> None:
    for name, big, who in PAIRS[:pairs]:
        if not (MODELS / big).is_file() or not (MODELS / SMALL[who]).is_file():
            print(f"guess: {name}: skipped, the models are not there (tools/download_models.py)")
            continue
        path = prompts_of(who, number, tmp)
        out = run(exe, "same", MODELS / big, MODELS / SMALL[who], path, count, timeout=3600)
        words = out.split("\n")[-2].split()
        ok = words[:4] == ["same", str(number), "of", str(number)]
        check(ok, f"guess: {name}: {out[-300:]}")
        print(
            f"guess: {name}: the same {count} tokens after {words[1]} of {number} prompts;", end=""
        )
        print(f" {100 * int(words[7]) / max(int(words[5]), 1):.0f}% of the guesses were right")


def test(exe: Path, quick: bool, pairs: int = 1) -> None:
    """`quick`: without real models. `check` has one pair: all take ten minutes."""
    rule(exe)
    with tempfile.TemporaryDirectory(prefix="scepter guess ") as d:
        small(exe, Path(d))
        if not quick:
            real(exe, Path(d), 48, 50, pairs)


def numbers(out: str) -> list[list[float]]:
    return [[float(v) for v in x.split()] for x in out.splitlines() if x[:1].isdigit()]


def speed(exe: Path, args: argparse.Namespace) -> None:
    print("| Model | guesses by | temperature | without | with | faster | for one prompt ", end="")
    print("| right | tokens in a step |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- | --- |", flush=True)
    with tempfile.TemporaryDirectory(prefix="scepter guess ") as d:
        for name, big, who in PAIRS:
            if not (MODELS / big).is_file():
                continue
            path = prompts_of(who, args.prompts, Path(d))
            pair = (MODELS / big, MODELS / SMALL[who], path)
            for t in args.temperature:
                rows = numbers(run(exe, "speed", *pair, args.count, t, timeout=7200))
                n, a, b, guessed, right, steps = (sum(r[i] for r in rows) for i in range(6))
                each = [r[1] / r[2] for r in rows]
                cells = [name, f"{Path(SMALL[who]).stem}", f"{t}"]
                cells += [f"{1000 * n / a:.1f}", f"{1000 * n / b:.1f}", f"**{a / b:.2f}x**"]
                cells += [
                    f"{min(each):.2f} to {max(each):.2f}, median {statistics.median(each):.2f}"
                ]
                cells += [f"{100 * right / max(guessed, 1):.0f}%", f"{n / steps:.2f}"]
                print("| " + " | ".join(cells) + " |", flush=True)


def leave(exe: Path, args: argparse.Namespace) -> None:
    print("| Model | layer | sure | without | early exit | faster | left early ", end="")
    print("| words as the whole model |\n| --- | --- | --- | --- | --- | --- | --- | --- |")
    with tempfile.TemporaryDirectory(prefix="scepter guess ") as d:
        for name, big, who in PAIRS[:2]:
            if not (MODELS / big).is_file():
                continue
            path = prompts_of(who, args.prompts, Path(d))
            layers = {"SmolLM2 360M, Q8_0": 32, "SmolLM2 1.7B, Q4_K_M": 24}[name]
            for part in (0.5, 0.75, 0.875):
                for sure in (0.5, 0.9):
                    layer = int(layers * part)
                    out = run(
                        exe, "exit", MODELS / big, path, args.count, layer, sure, timeout=7200
                    )
                    n, a, b, exits, _first, agree = (
                        sum(c) for c in zip(*numbers(out), strict=True)
                    )
                    cells = [name, f"{layer} of {layers}", f"{sure}", f"{1000 * n / a:.1f}"]
                    cells += [f"{1000 * n / b:.1f}", f"{a / b:.2f}x", f"{100 * exits / n:.0f}%"]
                    print("| " + " | ".join([*cells, f"{100 * agree / n:.0f}%"]) + " |", flush=True)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["test", "speed", "exit"])
    ap.add_argument("--count", type=int, default=64)
    ap.add_argument("--prompts", type=int, default=50)
    ap.add_argument("--temperature", type=float, nargs="*", default=[0.0, 0.7])
    ap.add_argument("--quick", action="store_true", help="test: without the real models")
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    os.environ.setdefault("PYTHONIOENCODING", "utf-8")
    exe = build("guess", True)
    if args.what == "test":
        test(exe, args.quick, len(PAIRS))
    elif args.what == "speed":
        speed(exe, args)
    else:
        leave(exe, args)
    print("llm_guess:", f"{len(failed)} failed" if failed else "done")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
