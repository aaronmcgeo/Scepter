"""How well a model predicts a real text, in Scepter and in llama.cpp: the perplexity.

    python tools/llm_perplexity.py [MODEL ...] [--formats bf16,q8,q4] [--chunks 100]
    python tools/llm_perplexity.py [MODEL ...] --texts      how often both write the same

Quantized numbers are rounded, so the answers differ a little from those of the original model, and
from one engine to the other. The perplexity shows whether they are as good: about how many tokens a
model hesitates between, on average. Lower is better. Scepter has to stay within 1% of llama.cpp.

The text is the test part of WikiText-2 (raw), which is downloaded and stays outside the repository.
The method is that of llama-perplexity: pieces of 512 tokens, each read on its own, and the second
half of a piece is predicted from all that comes before each token.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import urllib.request
import zipfile
from pathlib import Path

from llm_common import EXE, MODELS, ROOT, build, check, failed, run
from llm_speed import FILES, llama_folder

SOURCE = "https://huggingface.co/datasets/ggml-org/ci/resolve/main/wikitext-2-raw-v1.zip"
TEXT = MODELS / "texts" / "wikitext-2-raw" / "wiki.test.raw"
CONTEXT = 512
LIMIT = 0.01


def text() -> Path:
    if not TEXT.is_file():
        TEXT.parent.parent.mkdir(parents=True, exist_ok=True)
        archive = TEXT.parent.parent / "wikitext-2-raw-v1.zip"
        urllib.request.urlretrieve(SOURCE, archive)
        with zipfile.ZipFile(archive) as z:
            z.extract("wikitext-2-raw/wiki.test.raw", TEXT.parent.parent)
        archive.unlink()
    return TEXT


def plain(text: bytes) -> str:
    return text.decode("utf-8", "replace").replace("\r\n", "\n")


def words(model: str, kind: str, path: Path, exe: Path) -> None:
    """20 beginnings, and the 32 likeliest tokens after them, from both engines."""
    prompts = json.loads((ROOT / "tests/llm/reference/prompts.json").read_text(encoding="utf-8"))
    starts = [p["text"] for p in prompts if p["kind"] == "text"]
    same, common = 0, []
    for start in starts:
        ours = run(exe, path, "say", start, 32)
        cmd = [llama_folder() / f"llama-completion{EXE}", "-m", path, "-no-cnv", "-p", start]
        cmd += ["-n", 32, "--temp", 0, "-t", 4, "--no-display-prompt", "--no-escape", "--simple-io"]
        r = subprocess.run([*map(str, cmd)], capture_output=True, stdin=subprocess.DEVNULL)
        a = ours.split()
        b = plain(r.stdout).replace("[end of text]", "").split()
        same += a == b
        pairs = enumerate(zip(a, b, strict=False))
        first = next((k for k, (x, y) in pairs if x != y), min(len(a), len(b)))
        common.append(first / max(len(a), len(b), 1))
    share = sum(common) / len(common)
    print(f"| {model} | {kind} | {same} of {len(starts)} | {share:.0%} |", flush=True)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--texts", action="store_true")
    ap.add_argument("models", nargs="*", default=["smollm2-135m", "qwen2.5-0.5b"])
    ap.add_argument("--formats", type=lambda s: s.split(","), default=["bf16", "q8", "q4"])
    ap.add_argument("--chunks", type=int, default=100)
    args = ap.parse_args()
    exe = build("run", True)
    if args.texts:
        print("| Model | Format | The same text | Words before the first difference |")
        print("| --- | --- | --- | --- |", flush=True)
        for model in args.models:
            for kind in args.formats:
                path = MODELS / FILES[model].get("gguf-bf16" if kind == "bf16" else kind, "missing")
                if path.is_file():
                    words(model, kind, path, exe)
        return
    file = text()
    print(f"WikiText-2, {args.chunks} pieces of {CONTEXT} tokens\n")
    print("| Model | Format | Scepter | llama.cpp | Difference |")
    print("| --- | --- | --- | --- | --- |", flush=True)
    for model in args.models:
        for kind in args.formats:
            path = MODELS / FILES[model].get("gguf-bf16" if kind == "bf16" else kind, "missing")
            if not path.is_file():
                continue
            ours = float(run(exe, path, "perplexity", file, args.chunks, timeout=7200).split()[-1])
            cmd = [llama_folder() / f"llama-perplexity{EXE}", "-m", path, "-f", file, "-t", 4]
            cmd += ["-c", CONTEXT, "-b", CONTEXT, "--chunks", args.chunks]
            r = subprocess.run([*map(str, cmd)], capture_output=True, timeout=7200)
            said = (r.stdout + r.stderr).decode("utf-8", "replace")
            found = re.search(r"Final estimate: PPL = ([\d.]+)", said)
            if found is None:
                check(False, f"{path.name}: llama-perplexity: {said[-300:]}")
                continue
            theirs = float(found[1])
            apart = ours / theirs - 1
            check(abs(apart) <= LIMIT, f"{path.name}: {ours:.4f}, llama.cpp {theirs:.4f}")
            print(f"| {model} | {kind} | {ours:.4f} | {theirs:.4f} | {apart:+.2%} |", flush=True)
    if failed:
        raise SystemExit(f"llm_perplexity: {len(failed)} failed")


if __name__ == "__main__":
    main()
