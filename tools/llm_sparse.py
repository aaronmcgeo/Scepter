"""Models of which only a part is computed for every token (docs/llm/sparse.md).

    python tools/llm_sparse.py convert          ProSparse-MiniCPM-1B-{BF16,Q8_0,Q4_K_M}.gguf
    python tools/llm_sparse.py convert --as-is  the same with the neurons in the order of the model
    python tools/llm_sparse.py active           how many neurons of each layer are active
    python tools/llm_sparse.py quality          is the text as good as with all neurons?
    python tools/llm_sparse.py speed            with and without skipping, taking turns
    python tools/llm_sparse.py edge             all logits against PyTorch, with the border at 0

There are no such files to download, and other converters do not know its activation: every number
below 0.03 becomes 0, which silences five of six neurons. The key `scepter.silent_below` says so.

The neurons of a layer can stand in any order. Here those that are active most often in a sample of
text (the documentation of Scepter) come first, so that what is needed often stands together.

Everything that is written stays next to the models; nothing of it goes into the repository.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path

import gguf
import numpy as np
import torch
from gguf import GGMLQuantizationType as Q
from llm_big import EXPERTS, SPARSE, load, tokenizer
from llm_common import EXE, MODELS, ROOT, build, run
from llm_tiny import LAYER, WHOLE

FOLDER = MODELS / f"{SPARSE}-gguf"
NAME = "ProSparse-MiniCPM-1B"
SAMPLE = ("docs/vizier.md", "docs/tokenizer.md", "README.md")
TOKENS = 3072
# As in the code that comes with the model: what a person says stands between the two signs.
TEMPLATE = (
    "{% for message in messages %}{% if message['role'] == 'user' %}"
    "{{'<用户>' + message['content'].strip() + '<AI>'}}"
    "{% else %}{{message['content'].strip()}}{% endif %}{% endfor %}"
)


def orders(model: torch.nn.Module, least: float) -> list[torch.Tensor]:
    """The neurons of each layer, the most active first."""
    text = "\n\n".join((ROOT / p).read_text(encoding="utf-8") for p in SAMPLE)
    tokens = tokenizer(SPARSE)(text, add_special_tokens=False)["input_ids"][:TOKENS]
    layers = model.model.layers
    count = [torch.zeros(x.mlp.gate_proj.weight.shape[0]) for x in layers]

    def counter(i: int):  # noqa: ANN202
        def hook(_m: torch.nn.Module, _args: tuple, out: torch.Tensor) -> None:
            count[i] += (out[0] >= least).sum(0)

        return hook

    hooks = [x.mlp.gate_proj.register_forward_hook(counter(i)) for i, x in enumerate(layers)]
    for at in range(0, len(tokens), 511):
        model(torch.tensor([[1, *tokens[at : at + 511]]]))
        print(f"  {min(at + 511, len(tokens))} of {len(tokens)} tokens", flush=True)
    for h in hooks:
        h.remove()
    return [c.argsort(descending=True, stable=True) for c in count]


def metadata(w: gguf.GGUFWriter, c: dict) -> None:
    w.add_name(NAME)
    w.add_context_length(c["max_position_embeddings"])
    w.add_embedding_length(c["hidden_size"])
    w.add_block_count(c["num_hidden_layers"])
    w.add_feed_forward_length(c["intermediate_size"])
    w.add_head_count(c["num_attention_heads"])
    w.add_head_count_kv(c["num_key_value_heads"])
    w.add_layer_norm_rms_eps(c["rms_norm_eps"])
    w.add_rope_freq_base(10000.0)
    w.add_embedding_scale(float(c["scale_emb"]))
    w.add_residual_scale(c["scale_depth"] / math.sqrt(c["num_hidden_layers"]))
    w.add_logit_scale(c["hidden_size"] / c["dim_model_base"])
    w.add_float32("scepter.silent_below", c["hidden_act_param"])
    t = json.loads((MODELS / SPARSE / "tokenizer.json").read_text(encoding="utf-8"))
    vocab = t["model"]["vocab"]
    names = sorted(vocab, key=lambda n: vocab[n])
    special = {a["id"] for a in t["added_tokens"]}
    kinds, scores, rank = [], [], 0
    for i, name in enumerate(names):
        byte = len(name) == 6 and name.startswith("<0x")
        kinds.append((2 if name == "<unk>" else 3) if i in special else 6 if byte else 1)
        # Tokens that were learned first are merged first; the file has them in this order.
        rank += 1
        scores.append(0.0 if i in special or byte else -float(rank))
    w.add_tokenizer_model("llama")
    w.add_tokenizer_pre("default")
    w.add_token_list(names)
    w.add_token_scores(scores)
    w.add_token_types(kinds)
    w.add_bos_token_id(1)
    w.add_eos_token_id(2)
    w.add_unk_token_id(0)
    w.add_add_bos_token(True)
    w.add_add_eos_token(False)
    w.add_add_space_prefix(True)
    w.add_chat_template(TEMPLATE)


def write(path: Path, c: dict, weights: dict[str, torch.Tensor], kind: Q) -> None:
    w = gguf.GGUFWriter(path, "minicpm", use_temp_file=False)
    metadata(w, c)
    quantized = kind == Q.Q8_0
    w.add_file_type(gguf.LlamaFileType.MOSTLY_Q8_0 if quantized else gguf.LlamaFileType.MOSTLY_BF16)
    infos: list[tuple[str, torch.Tensor]] = []
    for name, t in weights.items():
        raw = Q.F32 if t.ndim == 1 else kind
        size = t.numel() * 4 if raw == Q.F32 else t.numel() * 2
        shape = list(t.shape)
        if raw == Q.Q8_0:
            size = t.numel() // 32 * 34
        if raw != Q.F32:
            shape[-1] = size // t.shape[0]
        w.add_tensor_info(
            name, shape, np.dtype(np.uint8 if raw != Q.F32 else np.float32), size, raw
        )
        infos.append((name, t))
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_ti_data_to_file()
    for _, t in infos:  # one after the other: all of them as f32 would not fit the memory
        if t.ndim == 1:
            w.write_tensor_data(t.float().numpy())
        elif quantized:
            w.write_tensor_data(gguf.quants.quantize(t.float().numpy(), Q.Q8_0))
        else:
            w.write_tensor_data(t.contiguous().view(torch.uint8).numpy())
    w.close()
    print(f"{path}: {path.stat().st_size / 1e6:.0f} MB", flush=True)


def convert(as_is: bool) -> None:
    from llm_speed import llama_folder

    c = json.loads((MODELS / SPARSE / "config.json").read_text(encoding="utf-8"))
    torch.set_grad_enabled(False)
    model = load(SPARSE)
    order = None if as_is else orders(model, c["hidden_act_param"])
    weights: dict[str, torch.Tensor] = {}
    heads, groups = c["num_attention_heads"], c["num_key_value_heads"]
    for key, t in model.state_dict().items():
        if key.startswith("lm_head."):  # the same matrix as the embedding
            continue
        stem, kind = key.rsplit(".", 1)
        if stem in WHOLE:
            weights[f"{WHOLE[stem]}.{kind}"] = t
            continue
        _, _, i, part = stem.split(".", 3)
        if part in ("self_attn.q_proj", "self_attn.k_proj"):
            n = heads if "q_proj" in part else groups
            t = t.reshape(n, 2, -1, t.shape[1]).transpose(1, 2).reshape(t.shape)
        if order is not None and part.startswith("mlp."):
            t = t[:, order[int(i)]] if part == "mlp.down_proj" else t[order[int(i)]]
        weights[f"blk.{i}.{LAYER[part]}.{kind}"] = t
    FOLDER.mkdir(exist_ok=True)
    name = NAME + ("-as-is" if as_is else "")
    source = FOLDER / f"{name}-BF16.gguf"
    write(source, c, weights, Q.BF16)
    if not as_is:
        write(FOLDER / f"{name}-Q8_0.gguf", c, weights, Q.Q8_0)
    del model, weights
    tool = llama_folder("official") / f"llama-quantize{EXE}"
    small = FOLDER / f"{name}-Q4_K_M.gguf"
    cmd = [str(tool), str(source), str(small), "Q4_K_M", "4"]
    subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print(f"{small}: {small.stat().st_size / 1e6:.0f} MB")
    if as_is:
        source.unlink()


# ---- measuring ----


def prompts(model: str, count: int) -> Path:
    """The tokens of the prompts of the reference, a line for each."""
    path = ROOT / "tests" / "llm" / "reference" / f"{model}.json"
    rows = json.loads(path.read_text(encoding="utf-8"))["prompts"]
    chosen = [rows[i * len(rows) // count] for i in range(count)]
    out = ROOT / "target" / "scepter" / "llm" / f"{model}-{count}.txt"
    lines = (" ".join(map(str, r["ids"])) + "\n" for r in chosen)
    out.write_text("".join(lines), encoding="utf-8", newline="\n")
    return out


def dense(exe: Path, *args: object) -> str:
    """The same program, which then computes all neurons."""
    os.environ["SCEPTER_DENSE"] = "1"
    try:
        return run(exe, *args, timeout=7200)
    finally:
        del os.environ["SCEPTER_DENSE"]


def active() -> None:
    from llm_perplexity import text

    exe = build("sparse", True)
    file = FOLDER / f"{NAME}-Q8_0.gguf"
    code = ROOT / "target" / "scepter" / "llm" / "code.txt"
    code.write_text(
        "".join(p.read_text(encoding="utf-8") for p in sorted((ROOT / "tools").glob("*.py"))),
        encoding="utf-8",
    )
    kinds = {"Wikipedia": text(), "Python": code}
    parts = {}
    for name, path in kinds.items():
        rows = run(exe, file, "active", path, 4096).splitlines()
        parts[name] = [float(r.split()[1]) for r in rows]
    print("Active neurons, 4,096 tokens of each kind of text\n")
    print("| Layer | " + " | ".join(kinds) + " |")
    print("| --- |" + " --- |" * len(kinds))
    for i in range(len(parts["Python"])):
        print(f"| {i} | " + " | ".join(f"{p[i]:.1%}" for p in parts.values()) + " |")
    means = (f"**{statistics.mean(p):.1%}**" for p in parts.values())
    print("| **all** | " + " | ".join(means) + " |")


def quality(chunks: int) -> None:
    from llm_perplexity import text

    exe = build("run", True)
    reference = ROOT / "tests" / "llm" / "reference" / f"{SPARSE}.json"
    rows = json.loads(reference.read_text(encoding="utf-8"))["prompts"]
    listed = ROOT / "target" / "scepter" / "llm" / f"{SPARSE}-greedy.txt"
    lines = (" ".join(map(str, r["ids"])) + "|" + " ".join(map(str, r["greedy"])) for r in rows)
    listed.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print("| Format | perplexity, all neurons | only active ones | difference | same 48 tokens |")
    print("| --- | --- | --- | --- | --- |", flush=True)
    for kind in ("BF16", "Q8_0", "Q4_K_M"):
        file = FOLDER / f"{NAME}-{kind}.gguf"
        a = float(dense(exe, file, "perplexity", text(), chunks).split()[-1])
        b = float(run(exe, file, "perplexity", text(), chunks, timeout=7200).split()[-1])
        x = dense(exe, file, "greedy", listed).splitlines()
        y = run(exe, file, "greedy", listed, timeout=7200).splitlines()
        same = sum(p == q for p, q in zip(x, y, strict=True))
        cells = f"{a:.4f} | {b:.4f} | {b / a - 1:+.2%} | {same} of {len(rows)}"
        print(f"| {kind} | {cells} |", flush=True)


def edge() -> None:
    """With its border at 0.03 the model jumps when rounding moves a neuron over it, so its logits
    cannot be compared closely. With the border at 0, a neuron next to it adds nearly nothing."""
    import struct

    import llm_reference
    from safetensors.torch import save_file

    torch.set_grad_enabled(False)
    reference = ROOT / "tests" / "llm" / "reference" / f"{SPARSE}.json"
    rows = json.loads(reference.read_text(encoding="utf-8"))["prompts"][: llm_reference.GROUP]
    model = load(SPARSE)
    for layer in model.model.layers:
        layer.mlp.act_fn.least = 0.0
    answers = llm_reference.all_at_once(model, [r["ids"] for r in rows], len(rows))
    del model
    folder = MODELS / "reference" / f"{SPARSE}-edge"
    folder.mkdir(parents=True, exist_ok=True)
    lines = []
    for i, (r, (read, after)) in enumerate(zip(rows, answers, strict=True)):
        new = torch.stack(after[: llm_reference.POSITIONS])
        save_file({"read": read.contiguous(), "new": new}, folder / f"p{i:02}.safetensors")
        tokens = " ".join(str(int(t)) for t in new.argmax(1))
        lines.append(" ".join(map(str, r["ids"])) + "|" + tokens)
    listed = folder / "prompts.txt"
    listed.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    # The same file with another border: only these four bytes are different.
    data = bytearray((FOLDER / f"{NAME}-BF16.gguf").read_bytes())
    key = b"scepter.silent_below"
    at = data.index(key) + len(key) + 4
    data[at : at + 4] = struct.pack("<f", 0.0)
    other = folder / "border-at-0.gguf"
    other.write_bytes(data)
    del data
    try:
        said = run(build("run", True), other, "logits", listed, folder, timeout=3600).splitlines()
    finally:
        other.unlink()
    most = max(float(v) for line in said for v in line.split())
    print(f"{len(said)} prompts, border at 0: no logit is more than {most:.6f} from PyTorch")
    if most > 1e-3:
        raise SystemExit("that is too much")


def speed(turns: int, threads: tuple[int, int]) -> None:
    from llm_speed import on_battery, others, shown, stay_awake

    exe = build("sparse", True)
    stay_awake()
    others("before")
    count = 64
    ways: list[tuple[str, str, Path, bool]] = []
    for kind in ("Q8_0", "Q4_K_M"):
        file = FOLDER / f"{NAME}-{kind}.gguf"
        ways += [
            (SPARSE, f"ProSparse {kind}, all neurons", file, True),
            (SPARSE, f"ProSparse {kind}, the active ones", file, False),
        ]
        plain = FOLDER / f"{NAME}-as-is-{kind}.gguf"
        if plain.is_file():
            ways.append((SPARSE, f"ProSparse {kind}, the active ones, not sorted", plain, False))
    file = MODELS / f"{EXPERTS}-gguf" / "granite-3.1-1b-a400m-instruct-Q4_K_M.gguf"
    ways += [
        (EXPERTS, "Granite Q4_K_M, all 32 experts", file, True),
        (EXPERTS, "Granite Q4_K_M, the 8 chosen ones", file, False),
    ]
    lists = {SPARSE: prompts(SPARSE, 10), EXPERTS: prompts(EXPERTS, 10)}
    got: dict[str, tuple[list[float], list[float], list[float]]] = {
        w[1]: ([], [], []) for w in ways
    }
    for _ in range(turns):
        for model, name, file, whole in random.sample(ways, len(ways)):
            what = "all" if whole and model == EXPERTS else "speed"
            args = (exe, file, what, lists[model], count, *threads)
            said = dense(*args) if whole else run(*args, timeout=3600)
            if on_battery():
                sys.exit("the charger was unplugged: these numbers would be worth nothing")
            for line in said.splitlines():
                read, read_ms, wrote, write_ms, part = map(float, line.split())
                got[name][0].append(1000 * read / read_ms)
                got[name][1].append(1000 * wrote / write_ms)
                got[name][2].append(part)
            time.sleep(2)
    print(
        f"{turns} turns, 10 prompts, {count} tokens after each; tokens per second, median (range)\n"
    )
    print("| | writing | reading | active neurons |")
    print("| --- | --- | --- | --- |")
    for name, (read, write, part) in got.items():
        some = f"{statistics.mean(part):.0%}" if any(part) else "all"
        print(f"| {name} | {shown(write)} | {shown(read)} | {some} |")
    print()
    others("after")


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    ap.add_argument("what", choices=["convert", "active", "quality", "speed", "edge"])
    ap.add_argument("--as-is", action="store_true")
    ap.add_argument("--chunks", type=int, default=40)
    ap.add_argument("--turns", type=int, default=5)
    ap.add_argument("--threads", type=lambda s: tuple(map(int, s.split(","))), default=(4, 4))
    args = ap.parse_args()
    if args.what == "convert":
        convert(args.as_is)
    elif args.what == "active":
        active()
    elif args.what == "edge":
        edge()
    elif args.what == "quality":
        quality(args.chunks)
    else:
        speed(args.turns, args.threads)


if __name__ == "__main__":
    main()
