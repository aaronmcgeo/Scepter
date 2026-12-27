"""Fetch the language models that Scepter is tested with, and describe them in docs/llm/models.md.

They go to a folder outside of the repository: SCEPTER_MODELS, or `scepter-models` next to it. The
revision of every repository is fixed here, so everybody tests with the same bytes. A file whose
SHA-256 is right is not fetched again, and a download that was interrupted goes on where it
stopped.

Usage: python tools/download_models.py [--list] [--docs] [name ...]
       Without names: the files that the tests in CI use (`small`).
"""

from __future__ import annotations

import argparse
import hashlib
import os
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MODELS = Path(os.environ.get("SCEPTER_MODELS", ROOT.parent / "scepter-models"))
DOC = ROOT / "docs" / "llm" / "models.md"
JSON = ("config.json", "generation_config.json", "tokenizer.json", "tokenizer_config.json")
CHAT = ("chat_template.jinja",)


@dataclass(frozen=True)
class Model:
    name: str  # also the folder
    role: str
    repo: str
    revision: str
    license: str
    files: tuple[str, ...]
    small: tuple[str, ...] = ()  # the files that the tests in CI use


SMOL, QWEN, LLAMA = "SmolLM2-135M-Instruct", "Qwen2.5-0.5B-Instruct", "Llama-3.2-1B-Instruct"
SET = [
    Model(
        "smollm2-135m",
        "the first tests, and CI",
        f"HuggingFaceTB/{SMOL}",
        "12fd25f773",
        "Apache-2.0",
        ("model.safetensors", *JSON),
        small=("model.safetensors", *JSON),
    ),
    Model(
        "smollm2-135m-gguf",
        "the first tests, and CI",
        f"bartowski/{SMOL}-GGUF",
        "09816acd5d",
        "Apache-2.0",
        (f"{SMOL}-Q8_0.gguf", f"{SMOL}-Q4_0.gguf", f"{SMOL}-Q4_K_M.gguf"),
        small=(f"{SMOL}-Q8_0.gguf", f"{SMOL}-Q4_0.gguf", f"{SMOL}-Q4_K_M.gguf"),
    ),
    Model(
        "qwen2.5-0.5b",
        "small",
        f"Qwen/{QWEN}",
        "7ae557604a",
        "Apache-2.0",
        ("model.safetensors", *JSON),
        small=JSON,
    ),
    Model(
        "qwen2.5-0.5b-gguf",
        "small",
        f"Qwen/{QWEN}-GGUF",
        "9217f5db79",
        "Apache-2.0",
        (f"{QWEN.lower()}-q4_k_m.gguf", f"{QWEN.lower()}-q8_0.gguf"),
    ),
    Model(
        "llama-3.2-1b",
        "the tokenizer and configuration of the main target",
        f"unsloth/{LLAMA}",
        "5a8abab4a5",
        "Llama 3.2 Community License",
        JSON,
        small=JSON,
    ),
    Model(
        "llama-3.2-1b-gguf",
        "the main target",
        f"bartowski/{LLAMA}-GGUF",
        "067b946cf0",
        "Llama 3.2 Community License",
        (f"{LLAMA}-Q4_K_M.gguf",),
    ),
    Model(
        "llama-3.2-3b-gguf",
        "as large as 8 GB of memory allow",
        "bartowski/Llama-3.2-3B-Instruct-GGUF",
        "5ab33fa94d",
        "Llama 3.2 Community License",
        ("Llama-3.2-3B-Instruct-Q4_K_M.gguf",),
    ),
    Model(
        "smollm2-360m-gguf",
        "guessing ahead: checks what the 135M model guesses",
        "bartowski/SmolLM2-360M-Instruct-GGUF",
        "7be6f65f1d",
        "Apache-2.0",
        ("SmolLM2-360M-Instruct-Q8_0.gguf",),
    ),
    Model(
        "smollm2-1.7b-gguf",
        "the same",
        "bartowski/SmolLM2-1.7B-Instruct-GGUF",
        "1f03464768",
        "Apache-2.0",
        ("SmolLM2-1.7B-Instruct-Q4_K_M.gguf",),
    ),
    Model(
        "qwen2.5-1.5b-gguf",
        "guessing ahead: checks what the 0.5B model guesses",
        "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
        "91cad51170",
        "Apache-2.0",
        ("qwen2.5-1.5b-instruct-q4_k_m.gguf",),
    ),
    Model(
        "prosparse-1b",
        "sparse: 88% of the neurons are silent (tools/llm_sparse.py turns it into a GGUF file)",
        "SparseLLM/ProSparse-MiniCPM-1B-sft",
        "b5eda1f721",
        "Apache-2.0",
        (
            "pytorch_model.bin",
            "config.json",
            "tokenizer.json",
            "tokenizer.model",
            "tokenizer_config.json",
        ),
    ),
    Model(
        "granite-1b-a400m",
        "mixture of experts: the reference",
        "ibm-granite/granite-3.1-1b-a400m-instruct",
        "0da7a48b02",
        "Apache-2.0",
        ("model.safetensors", *JSON),
        small=JSON,
    ),
    Model(
        "granite-1b-a400m-gguf",
        "mixture of experts: 8 of 32 for every token",
        "bartowski/granite-3.1-1b-a400m-instruct-GGUF",
        "940d2e1f9f",
        "Apache-2.0",
        ("granite-3.1-1b-a400m-instruct-Q4_K_M.gguf",),
    ),
]


def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while block := f.read(1 << 20):
            h.update(block)
    return h.hexdigest()


def fetch(model: Model, files: tuple[str, ...]) -> list[tuple[str, int, str]]:
    """The files of a model with their size and hash, after making sure that they are there."""
    from huggingface_hub import HfApi, hf_hub_download

    info = HfApi().model_info(model.repo, revision=model.revision, files_metadata=True)
    there = {s.rfilename: s for s in info.siblings or []}
    rows = []
    for name in (*files, *(c for c in CHAT if c in there)):
        about, path = there[name], MODELS / model.name / name
        want = about.lfs.sha256 if about.lfs else None
        if not path.is_file() or path.stat().st_size != about.size:
            print(f"{model.name}/{name}: {(about.size or 0) / 1e6:.0f} MB", flush=True)
            hf_hub_download(model.repo, name, revision=info.sha, local_dir=MODELS / model.name)
        have = digest(path)
        if want is not None and have != want:
            path.unlink()
            sys.exit(f"error: {path} was damaged and is deleted; run this again")
        rows.append((name, path.stat().st_size, have))
    return rows


def describe(found: dict[str, list[tuple[str, int, str]]]) -> str:
    lines = [
        "# Models",
        "",
        "Written by `python tools/download_models.py --docs`, which also fetches them. They are",
        "kept outside of the repository, in `scepter-models` next to it or in `SCEPTER_MODELS`.",
        "Scepter contains and redistributes none of them: each comes from its own page, under",
        "its own license.",
        "",
        "| Model | Used for | From | License |",
        "| --- | --- | --- | --- |",
    ]
    for m in SET:
        link = f"[{m.repo}](https://huggingface.co/{m.repo}/tree/{m.revision})"
        lines.append(f"| `{m.name}` | {m.role} | {link} | {m.license} |")
    lines += ["", "| File | Bytes | SHA-256 |", "| --- | --- | --- |"]
    for name, rows in found.items():
        lines += [f"| `{name}/{f}` | {size:,} | `{sha}` |" for f, size, sha in rows]
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("names", nargs="*")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--docs", action="store_true", help="every model, and write docs/llm/models.md")
    args = ap.parse_args()
    if args.list:
        for m in SET:
            state = "there" if all((MODELS / m.name / f).is_file() for f in m.files) else "missing"
            print(f"{m.name:<20} {state:<8} {m.role}")
        return 0
    known = {m.name for m in SET}
    if unknown := set(args.names) - known:
        sys.exit(f"error: unknown: {', '.join(sorted(unknown))}; known: {', '.join(sorted(known))}")
    chosen = [m for m in SET if args.docs or m.name in args.names or not args.names and m.small]
    # Nothing in the user's profile: the system disk may be small.
    os.environ.setdefault("HF_HOME", str(MODELS / ".cache"))
    os.environ.setdefault("HF_HUB_DISABLE_TELEMETRY", "1")
    every = args.docs or bool(args.names)
    found = {m.name: fetch(m, m.files if every else m.small) for m in chosen}
    for name, rows in found.items():
        print(f"{name}: {len(rows)} files, {sum(r[1] for r in rows) / 1e6:.0f} MB, all as expected")
    if args.docs:
        DOC.parent.mkdir(parents=True, exist_ok=True)
        DOC.write_text(describe(found), encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
