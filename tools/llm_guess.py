"""Guessing ahead and early exit in orb.llm (docs/llm/speculative.md, docs/llm/early-exit.md).

test:   with guesses, the text is the same as without, whoever guesses and however badly: very small
        models made here, and the pairs of PAIRS that are there, with 50 prompts. Sampled text is
        distributed as without guesses.
speed:  how much faster it is, and how often a guess is right: 50 prompts, with and without guesses
        taking turns.
text:   the same without a second model, where the text itself guesses (as the chat does it): 12
        questions of a chat, 12 about code and 12 summaries, and whether the text stays the same.
exit:   early exit: the speed, how many words are those that the whole model would choose, and the
        perplexity of the text by the whole model.

Usage: python tools/llm_guess.py test|speed|text|exit [--count N] [--prompts N] [--temperature T]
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


def repeated(model: llm_tiny.Tiny, vocab: int, size: int, rng: random.Random) -> list[int]:
    """A text after which the network writes two words that follow its last one inside of it."""
    for _ in range(200):
        text = [rng.randrange(vocab) for _ in range(size)]
        text[-1] = text[4]
        for _ in range(8):
            after = model.answer(text, 2)
            if text[5:7] == after:
                return text
            text[5:7] = after
    raise SystemExit("guess: there is no such text for this network")


def small(exe: Path, tmp: Path) -> None:
    """Models with random weights: somebody else, the same one, and a part of it guess."""
    cases = llm_tokens.texts()[:500]
    drawn: list[str] = []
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
        texts = [[rng.randrange(vocab) for _ in range(n)] for n in lengths]
        # Texts of five words, in which the same ones follow each other again and again.
        for n in (12, 40, 90):
            few = [rng.randrange(vocab) for _ in range(5)]
            texts.append([rng.choice(few) for _ in range(n)])
        texts.append(repeated(llm_tiny.Tiny(arch, vocab, 1), vocab, 300, rng))
        lengths = tuple(map(len, texts))
        rows = [" ".join(map(str, t)) + "|\n" for t in texts]
        path.write_text("".join(rows), encoding="utf-8", newline="\n")
        for file in ("model.gguf", "model.safetensors"):
            for who in ("self", "thin:2:0", other / file, "text", "text+self"):
                out = run(exe, "same", big / file, who, path, 40).split()
                ok = out[:4] == ["same", str(len(lengths)), "of", str(len(lengths))]
                check(ok, f"guess: {arch}, {file} by {who}: {' '.join(out)[:300]}")
                # Without guesses, or without wrong ones, this would prove nothing.
                guessed, right, from_text = int(out[5]), int(out[7]), int(out[9])
                if who == "self":
                    enough = right == guessed > 50
                elif who == "text+self":  # both had their turns
                    enough = 5 < from_text < guessed and right < guessed
                else:
                    enough = guessed > 50 and 0 < right < guessed or who == other / file
                check(enough, f"guess: {arch} by {who}: {right} of {guessed} right")
        # One conversation of all these texts, three times, with a memory for 120 tokens.
        short = tmp / "short.txt"
        short.write_text("".join(rows[:-1]), encoding="utf-8", newline="\n")
        for who in ("self", "thin:2:0", "text", "text+self"):
            out = run(exe, "endless", big / "model.gguf", who, short, 30, 120).split()
            turns = str(3 * len(rows[:-1]))
            ok = out[:4] == ["endless", turns, "of", turns] and int(out[5]) > 50
            ok = ok and int(out[9]) > 1000
            check(ok, f"guess: endless, {arch} by {who}: {' '.join(out)[:400]}")
        # Early exit that is never sure writes the same text; if it is always sure, another one.
        turns = str(3 * len(rows[:-1]))
        out = run(exe, "endless", big / "model.gguf", "exit:1:2.0", short, 30, 120).split()
        ok = out[:4] == ["endless", turns, "of", turns] and int(out[9]) > 1000
        check(ok, f"guess: endless, {arch}, never sure: {' '.join(out)[:400]}")
        out = run(exe, "endless", big / "model.gguf", "exit:1:0.0", short, 30, 120).split()
        ok = out[:4] == ["endless", turns, "of", turns] and min(int(out[5]), int(out[7])) > 500
        ok = ok and float(out[9]) < 1e-3  # what it expects next, against the whole network
        check(ok, f"guess: endless, {arch}, always sure: {' '.join(out)[:400]}")
        # Half of the network draws what the whole one sometimes takes, and sometimes does not. For
        # the text as a guesser: a text that repeats itself, because the network wrote it.
        again = tmp / "again.txt"
        again.write_text(rows[-1], encoding="utf-8")
        for who, file in (("thin:2:0", path), ("text", again)):
            out = run(exe, "drawn", big / "model.gguf", who, file, 4000)
            counts = [
                {int(k): int(v) for k, v in (line.split() for line in part.split("\n") if line)}
                for part in out.replace("\r", "").split("-\n")[:2]
            ]
            value, free = chi2(*counts)
            words = out.split()
            guessed, right = int(words[-3]), int(words[-1])
            check(0 < right < guessed, f"guess: {arch}: drawn: {right} of {guessed} right")
            # Six standard deviations: it never fails by accident, and the seeds are fixed anyway.
            limit = free + 6 * (2 * free) ** 0.5
            check(value < limit, f"guess: {arch} by {who}: drawn {value} for {free}")
            drawn.append(f"{who}: {right} of {guessed} right, chi2 {value:.0f} for {free}")
        try:
            said = run(exe, "same", big / "model.gguf", tmp / "llama-1" / "model.gguf", path, 4)
        except RuntimeError as e:
            said = str(e)
        if arch == "qwen2":
            check("E0609" in said, f"guess: another vocabulary: {said[:200]}")
    print("guess: Llama and Qwen2 with random weights, by five guessers: the same text, and")
    print("       sampled text is distributed as without them:", "; ".join(drawn))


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


# Name, the file, whose tokenizer and chat format.
ALONE = [
    ("Llama 3.2 1B, Q4_K_M", "llama-3.2-1b-gguf/Llama-3.2-1B-Instruct-Q4_K_M.gguf", "llama-3.2-1b"),
    ("SmolLM2 1.7B, Q4_K_M", "smollm2-1.7b-gguf/" + SMOL.format("1.7B", "Q4_K_M"), "smollm2-135m"),
    ("Qwen2.5 1.5B, Q4_K_M", "qwen2.5-1.5b-gguf/qwen2.5-1.5b-instruct-q4_k_m.gguf", "qwen2.5-0.5b"),
    (
        "Granite 3.1 1B, 8 of 32 experts, Q4_K_M",
        "granite-1b-a400m-gguf/granite-3.1-1b-a400m-instruct-Q4_K_M.gguf",
        "granite-1b-a400m",
    ),
]


def tasks(whose: str, kinds: tuple[str, ...], path: Path) -> int:
    """The questions of tests/llm/reference/tasks.json as this model gets them."""
    from transformers import AutoTokenizer

    file = ROOT / "tests" / "llm" / "reference" / "tasks.json"
    t = AutoTokenizer.from_pretrained(MODELS / whose)
    rows = []
    for task in json.loads(file.read_text(encoding="utf-8")):
        if task["kind"] in kinds:
            said = [{"role": "user", "content": task["text"]}]
            text = t.apply_chat_template(said, tokenize=False, add_generation_prompt=True)
            ids = t(text, add_special_tokens=False)["input_ids"]
            rows.append(" ".join(map(str, ids)) + "|\n")
    path.write_text("".join(rows), encoding="utf-8", newline="\n")
    return len(rows)


def by_text(exe: Path, args: argparse.Namespace, temperature: float) -> None:
    print(f"\n{args.count} tokens after each question, temperature {temperature}\n")
    print("| Model | | without | with | faster | for one question | right | tokens in a step |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- |", flush=True)
    kinds = ("chat", "code", "summary")
    with tempfile.TemporaryDirectory(prefix="scepter guess ") as d:
        path = Path(d) / "tasks.txt"
        for name, file, whose in ALONE:
            if args.models and not any(m in file for m in args.models):
                continue
            if not (MODELS / file).is_file() or not (MODELS / whose / "tokenizer.json").is_file():
                print(f"| {name} | skipped: the files are not there |")
                continue
            for kind in kinds:
                tasks(whose, (kind,), path)
                ask = (MODELS / file, "text", path, args.count, temperature)
                rows = numbers(run(exe, "speed", *ask, timeout=7200))
                n, a, b, guessed, right, steps = (sum(r[i] for r in rows) for i in range(6))
                each = [r[1] / r[2] for r in rows]
                cells = [name, kind, f"{1000 * n / a:.1f}", f"{1000 * n / b:.1f}"]
                cells += [f"**{a / b:.2f}x**"]
                cells += [
                    f"{min(each):.2f} to {max(each):.2f}, median {statistics.median(each):.2f}"
                ]
                cells += [f"{100 * right / max(guessed, 1):.0f}%", f"{n / steps:.2f}"]
                print("| " + " | ".join(cells) + " |", flush=True)
            if temperature > 0:  # another text, with the same probabilities: `test` checks that
                continue
            count = tasks(whose, kinds, path)
            out = run(exe, "same", MODELS / file, "text", path, 64, timeout=7200)
            words = out.strip().split("\n")[-1].split()
            check(words[:4] == ["same", str(count), "of", str(count)], f"{name}: {out[-300:]}")
            print(
                f"| {name} | the same 64 tokens after {words[1]} of {count} questions |", flush=True
            )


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
    ap.add_argument("what", choices=["test", "speed", "text", "exit"])
    ap.add_argument("--count", type=int, default=64)
    ap.add_argument("--prompts", type=int, default=50)
    ap.add_argument("--temperature", type=float, nargs="*", default=[0.0, 0.7])
    ap.add_argument("--models", nargs="*", help="text: only files with these names")
    ap.add_argument("--quick", action="store_true", help="test: without the real models")
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    os.environ.setdefault("PYTHONIOENCODING", "utf-8")
    exe = build("guess", True)
    if args.what == "test":
        test(exe, args.quick, len(PAIRS))
    elif args.what == "speed":
        speed(exe, args)
    elif args.what == "text":
        for temperature in args.temperature:
            by_text(exe, args, temperature)
    else:
        leave(exe, args)
    print("llm_guess:", f"{len(failed)} failed" if failed else "done")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
