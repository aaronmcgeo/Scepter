"""Tests of language models (tests/llm/) against the reference implementations.

1. small: files made here, with every format and every kind of metadata, against the readers of the
   `gguf` and `safetensors` packages. Every number of every tensor is compared.
2. fuzz: damaged copies of those files. Each has to load or give an error E06xx, in 2 seconds.
3. tokens: the tokenizer against `tokenizers` (tools/llm_tokens.py), with small tokenizers made
   here, damaged ones, and those of the models that are there.
4. tiny: very small networks with random weights, made here, against NumPy, and damaged ones
   (tools/llm_tiny.py).
5. real: the files of tools/download_models.py that are there.
6. model: those models against `transformers` (tools/llm_logits.py).

Usage: python tools/llm_test.py [--fuzz N] [--seed N]
       [--only small|fuzz|tokens|tiny|guess|real|model]
                                [--release] [--quick] [--speed]
--quick: of the whole models only SmolLM2. --speed: with --release, against `tokenizers`.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
from collections import Counter
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import gguf
import llm_guess
import llm_logits
import llm_tiny
import llm_tokens
import numpy as np
from gguf import GGMLQuantizationType as Q
from gguf import GGUFReader, GGUFValueType
from llm_common import MODELS, ROOT, build, check, failed, run
from safetensors.numpy import load_file, save_file

FORMATS = {
    Q.F32: "f32",
    Q.F16: "f16",
    Q.BF16: "bf16",
    Q.Q8_0: "q8_0",
    Q.Q4_0: "q4_0",
    Q.Q4_K: "q4_k",
    Q.Q6_K: "q6_k",
    Q.Q4_1: "q4_1",
    Q.Q5_0: "q5_0",
    Q.Q5_1: "q5_1",
}


# ---- files made here ----


def blocks(rng: np.random.Generator, kind: Q, rows: int, row: int) -> np.ndarray:
    """Random bytes that are a valid tensor of this format, with scales of a sensible size."""
    numbers, size = gguf.GGML_QUANT_SIZES[kind]
    data = rng.integers(0, 256, (rows, row // numbers, size), dtype=np.uint8)
    two = (Q.Q4_K, Q.Q4_1, Q.Q5_1)
    scales = [208] if kind == Q.Q6_K else [0, 2] if kind in two else [0]
    for at in scales:
        halves = rng.normal(0, 0.01, (rows, row // numbers)).astype("<f2")
        data[..., at : at + 2] = halves[..., None].view(np.uint8)
    data[0, 0] = 0  # a block of zeros
    return data.reshape(rows, -1)


def small_gguf(path: Path, seed: int = 1) -> None:
    rng = np.random.default_rng(seed)
    w = gguf.GGUFWriter(path, "llama")
    w.add_uint8("t.u8", 200)
    w.add_int8("t.i8", -100)
    w.add_uint16("t.u16", 60000)
    w.add_int16("t.i16", -30000)
    w.add_uint32("t.u32", 4000000000)
    w.add_int32("t.i32", -2000000000)
    w.add_uint64("t.u64", 1 << 62)
    w.add_int64("t.i64", -(1 << 62))
    w.add_float32("t.f32", 0.1)
    w.add_float64("t.f64", 0.1)
    w.add_bool("t.yes", True)
    w.add_string("t.text", "é, 世界, 🙂\n\ttab")
    w.add_string("t.empty", "x")
    w.add_array("t.words", ["a", "", "längere Wörter", "🙂"] * 5)
    w.add_array("t.ints", [1, -2, 3])
    w.add_array("t.floats", [0.5, -1.25, 3e10])
    w.add_array("t.flags", [True, False])
    w.add_array("t.nested", [[1, 2], [3], [4, 5, 6]])
    w.add_embedding_length(64)
    w.add_block_count(2)
    w.add_head_count(4)
    w.add_head_count_kv(2)
    w.add_context_length(128)
    w.add_feed_forward_length(128)
    w.add_layer_norm_rms_eps(1e-5)
    w.add_token_list(["<s>", "a", "b"])
    w.add_tensor("token_embd.weight", rng.normal(size=(3, 64)).astype(np.float32))
    special = [0.0, -0.0, 1.0, 65504.0, 6e-8, 6.1e-5, np.inf, -np.inf]
    w.add_tensor("half", np.array(special, dtype=np.float16))
    brain = rng.normal(size=(2, 6)).astype("<f4").view("<u2")[:, 1::2]
    w.add_tensor("brain", brain.copy().view(np.uint8), raw_dtype=Q.BF16)
    w.add_tensor("cube", rng.normal(size=(2, 3, 5)).astype(np.float16))
    w.add_tensor("four", rng.normal(size=(1, 1, 3, 5)).astype(np.float32))
    w.add_tensor("four, a list", rng.normal(size=(1, 1, 1, 7)).astype(np.float32))
    for kind in list(FORMATS)[3:]:
        w.add_tensor(kind.name.lower(), blocks(rng, kind, 3, 512), raw_dtype=kind)
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


def weights(rng: np.random.Generator, kind: Q, *shape: int) -> tuple[np.ndarray, None, Q]:
    """What `add_tensor` needs for random weights of this format."""
    if kind in (Q.F32, Q.F16, Q.BF16):
        plain = rng.normal(0, 0.1, shape)
        if kind != Q.BF16:
            return plain.astype(np.float32 if kind == Q.F32 else np.float16), None, kind
        brain = plain.astype("<f4").view("<u2")[..., 1::2]
        return brain.copy().view(np.uint8), None, kind
    data = blocks(rng, kind, int(np.prod(shape[:-1])), shape[-1])
    if kind == Q.Q8_0:
        cells = data.reshape(len(data), -1, 34)[..., 2:]
        cells[cells == 128] = 129
    return data.reshape(*shape[:-1], -1), None, kind


def product_file(path: Path) -> None:
    """Matrices of every format, with row lengths that fit the kernels and others."""
    rng = np.random.default_rng(3)
    w = gguf.GGUFWriter(path, "llama")
    for rows, row in ((201, 512), (3, 256), (33, 576), (100, 77), (17, 1300)):
        plain = rng.normal(size=(rows, row))
        w.add_tensor(f"f32 {rows}", plain.astype(np.float32))
        w.add_tensor(f"f16 {rows}", plain.astype(np.float16))
        brain = plain.astype("<f4").view("<u2")[:, 1::2]
        w.add_tensor(f"bf16 {rows}", brain.copy().view(np.uint8), raw_dtype=Q.BF16)
        for kind in list(FORMATS)[3:]:
            if row % gguf.GGML_QUANT_SIZES[kind][0] == 0:
                data = blocks(rng, kind, rows, row)
                if kind == Q.Q8_0:  # nobody writes -128: the scale makes the largest number 127
                    cells = data.reshape(rows, -1, 34)[..., 2:]
                    cells[cells == 128] = 129
                w.add_tensor(f"{kind.name} {rows}", data, raw_dtype=kind)
    # Feed-forward parts with 6 experts, and with 512 neurons.
    for kind in FORMATS:
        for name, *shape in (
            ("experts gate", 6, 256, 256),
            ("experts up", 6, 256, 256),
            ("experts down", 6, 256, 256),
            ("neurons gate", 512, 256),
            ("neurons up", 512, 256),
            ("neurons down", 256, 512),
        ):
            w.add_tensor(f"{name} {FORMATS[kind]}", *weights(rng, kind, *shape))
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()


def products(exe: Path, tmp: Path) -> None:
    """x @ w^T + bias with weights of every format as they are in the file: against w as f32, and
    the fast kernels against the plain ones."""
    path = tmp / "products.gguf"
    product_file(path)
    fast, slow = tmp / "fast.safetensors", tmp / "plain.safetensors"
    lines = [line.split(" ") for line in run(exe, "project", path, fast).splitlines()]
    os.environ["SCEPTER_TENSOR"] = "reference"
    run(exe, "project", path, slow)
    del os.environ["SCEPTER_TENSOR"]
    a, b = load_file(fast), load_file(slow)
    apart = {k: float(np.abs(a[k] - b[k]).max() / (np.abs(b[k]).max() + 1e-30)) for k in b}
    worst = max(apart, key=lambda k: (apart[k] != apart[k], apart[k]))  # not a number is the worst
    check(apart[worst] < 1e-5, f"products: {worst}: {apart[worst]} from the plain way")
    check(len(lines) == 84, f"products: {len(lines)} matrices")
    for kind, rows, row, same, most in lines:
        # Quantized weights are multiplied with activations of 8 bits.
        limit = 1e-6 if kind in ("f32", "f16", "bf16") else 0.004
        if kind in ("experts", "neurons"):  # three products, one after the other
            limit = 1e-5 if rows in ("f32", "f16", "bf16") or kind == "neurons" else 0.03
        ok = same == "True" and float(most) < limit
        check(ok, f"products: {kind}, {rows} x {row}: rows equal {same}, products {most} apart")
    print(
        f"products: {len({x[1] for x in lines if x[0] == 'experts'})} formats,"
        f" {len(lines)} matrices and feed-forward parts: right;"
        f" the fast kernels at most {apart[worst]:.0e} from the plain ones"
    )


def small_safetensors(path: Path) -> None:
    rng = np.random.default_rng(2)
    save_file(
        {
            "a.weight": rng.normal(size=(5, 7)).astype(np.float32),
            "b": rng.normal(size=(4,)).astype(np.float16),
            "c.d.e": rng.normal(size=(2, 3, 4)).astype(np.float32),
            "scalar": np.array(2.5, dtype=np.float32),
            "nothing": np.zeros((0, 3), dtype=np.float32),
        },
        path,
        metadata={"format": "pt", "note": 'a "quoted" \\ text'},
    )


# ---- comparing ----


def records(path: Path) -> list[list[str]]:
    text = path.read_bytes().decode("utf-8")
    return [r.split("\x01") for r in text.split("\x02")[:-1]]


def fields_of(reader: GGUFReader, key: str) -> list[str] | None:
    """What files.scep has to write for a metadata entry."""
    f = reader.fields[key]
    kind = f.types[0]
    if kind == GGUFValueType.ARRAY:
        if len(f.types) > 2:  # a list of lists: only its size
            return None
        inner, values = f.types[1], f.contents()
        out = ["array", str(int(inner)), str(len(values))]
        if inner == GGUFValueType.BOOL:
            return [*out, *(str(int(v)) for v in values)]
        return [*out, *(v if isinstance(v, str) else str(v) for v in values)]
    v = f.contents()
    if kind == GGUFValueType.STRING:
        return ["text", v]
    if kind == GGUFValueType.BOOL:
        return ["bool", str(v)]
    return ["float" if isinstance(v, float) else "int", str(v)]


def same_fields(have: list[str], want: list[str]) -> bool:
    if have == want:
        return True
    is_float = want[0] == "float" or want[:2] in (["array", "6"], ["array", "12"])
    return (
        is_float
        and len(have) == len(want)
        and all(
            a == b or re.match(r"[-\d.]", a) is not None and float(a) == float(b)
            for a, b in zip(have, want, strict=True)
        )
    )


def shape_of(t: gguf.ReaderTensor) -> list[int]:
    """As in PyTorch. Some files have four dimensions for every tensor, the last ones of size 1."""
    shape = [int(d) for d in t.shape]
    while len(t.shape) == 4 and len(shape) > 1 and shape[-1] == 1:
        shape.pop()
    return shape[::-1]


def compare_gguf(exe: Path, path: Path, tmp: Path, every: bool) -> str:
    out, values = tmp / "out.txt", tmp / "out.safetensors"
    reader = GGUFReader(path)
    known = [t for t in reader.tensors if t.tensor_type in FORMATS]
    if len(known) < len(reader.tensors):
        first = next(t for t in reader.tensors if t.tensor_type not in FORMATS)
        got = run(exe, path, out)
        want = f"E0604: unsupported tensor type {first.tensor_type.name}"
        check(got.startswith(want) and first.name in got, f"{path.name}: {got.strip()}")
        return f"has {first.tensor_type.name} tensors: {got.strip()}"
    chosen = known if every else []
    for kind in FORMATS if not every else ():  # the smallest and one in the middle of each format
        of = sorted((t for t in known if t.tensor_type == kind), key=lambda t: int(t.n_elements))
        chosen += {t.name: t for t in (of[0], of[len(of) // 2])}.values() if of else []
    said = run(exe, path, out, values, *(t.name for t in chosen))
    if said:
        check(False, f"{path.name}: {said.strip()}")
        return said.strip()
    found = records(out)
    meta = {r[0]: r[1:] for r in found if r[0] not in ("tensor", "version", "config")}
    keys = [k for k in reader.fields if not k.startswith("GGUF.")]
    check(list(meta) == keys, f"{path.name}: the keys of the metadata")
    for key in keys:
        want = fields_of(reader, key)
        have = meta.get(key, [])
        ok = have[:1] == ["array"] if want is None else same_fields(have, want)
        check(ok, f"{path.name}: {key}: {str(have)[:100]} instead of {str(want)[:100]}")
    version = int(reader.fields["GGUF.version"].contents())
    check(["version", str(version)] in found, f"{path.name}: version {version}")
    tensors = [r[1:] for r in found if r[0] == "tensor"]
    want_tensors = [
        [
            t.name,
            str(shape_of(t)),
            FORMATS[t.tensor_type],
            str(int(t.data_offset)),
            str(int(t.n_bytes)),
        ]
        for t in reader.tensors
    ]
    check(tensors == want_tensors, f"{path.name}: the list of tensors")
    ours = load_file(values)
    numbers = 0
    for t in chosen:
        want = gguf.quants.dequantize(t.data, t.tensor_type).reshape(ours[t.name].shape)
        have = ours[t.name]
        numbers += want.size
        with np.errstate(invalid="ignore"):
            far = np.nan_to_num(np.abs(have - want), nan=0.0, posinf=0.0)
            scale = max(float(np.nanmax(np.where(np.isfinite(want), np.abs(want), 0))), 1e-30)
        same_kind = np.array_equal(np.isfinite(have), np.isfinite(want))
        ok = same_kind and float(far.max()) <= 3e-7 * scale
        check(ok, f"{path.name}: the numbers of {t.name} ({t.tensor_type.name}), {far.max()}")
    return f"{len(keys)} entries, {len(tensors)} tensors, {numbers:,} numbers of {len(chosen)}"


def compare_safetensors(exe: Path, path: Path, tmp: Path, every: bool) -> str:
    out, values = tmp / "out.txt", tmp / "out.safetensors"
    with path.open("rb") as f:
        length = struct.unpack("<Q", f.read(8))[0]
        header = json.loads(f.read(length))
    header.pop("__metadata__", None)
    names = list(header)
    chosen = names if every else sorted(names, key=lambda n: np.prod(header[n]["shape"]))[:3]
    said = run(exe, path, out, values, *chosen)
    check(said == "", f"{path.name}: {said}")
    want = [
        [
            n,
            str(e["shape"]),
            e["dtype"].lower(),
            str(8 + length + e["data_offsets"][0]),
            str(e["data_offsets"][1] - e["data_offsets"][0]),
        ]
        for n, e in header.items()
    ]
    check([r[1:] for r in records(out)] == want, f"{path.name}: the list of tensors")
    ours = load_file(values)
    if all(header[n]["dtype"] != "BF16" for n in names):
        theirs = load_file(path)
        for n in chosen:
            same = np.array_equal(theirs[n].astype(np.float32), ours[n])
            check(same, f"{path.name}: the numbers of {n}")
        return f"{len(names)} tensors, the numbers of {len(chosen)}"
    import torch  # NumPy has no bfloat16
    from safetensors import safe_open

    with safe_open(path, "pt") as f:
        for n in chosen:
            same = torch.equal(f.get_tensor(n).float(), torch.from_numpy(ours[n]))
            check(same, f"{path.name}: the numbers of {n}")
    return f"{len(names)} tensors, the numbers of {len(chosen)}"


def small(exe: Path, tmp: Path) -> None:
    print("small.gguf:", compare_gguf(exe, tmp / "small.gguf", tmp, True))
    small_safetensors(tmp / "small.safetensors")
    print("small.safetensors:", compare_safetensors(exe, tmp / "small.safetensors", tmp, True))
    # The same tensors in two files with an index.
    all_ = load_file(tmp / "small.safetensors")
    names = list(all_)
    parts = {"part-1.safetensors": names[:2], "part-2.safetensors": names[2:]}
    for part, ns in parts.items():
        save_file({n: all_[n] for n in ns}, tmp / part)
    index = {"weight_map": {n: part for part, ns in parts.items() for n in ns}}
    (tmp / "model.safetensors.index.json").write_text(json.dumps(index), encoding="utf-8")
    run(exe, tmp / "model.safetensors.index.json", tmp / "o.txt", tmp / "o.safetensors", *names)
    ours = load_file(tmp / "o.safetensors")
    ok = set(ours) == set(names) and all(np.array_equal(ours[n], all_[n]) for n in names)
    check(ok, "a model in two files")
    # Files that are not models.
    for name, data, want in (
        ("none.gguf", None, "E0601"),
        ("empty.gguf", b"", "E0601"),
        ("text.gguf", b"hello, world", "E0602"),
        ("big.gguf", b"GGUF\x00\x00\x00\x03" + bytes(16), "E0602"),
        ("old.gguf", b"GGUF\x01\x00\x00\x00" + bytes(16), "E0602"),
        ("text.safetensors", b"hello, world, this is no model", "E0602"),
        ("list.safetensors", struct.pack("<Q", 2) + b"[]", "E0603"),
    ):
        if data is not None:
            (tmp / name).write_bytes(data)
        said = run(exe, tmp / name, "touch")
        check(said.startswith(want), f"{name}: {said.strip()} instead of {want}")


# ---- damaged files ----


def damage(data: bytes, rng: random.Random) -> bytes:
    b = bytearray(data)
    numbers = (0, 1, 7, 255, 1 << 16, 1 << 31, (1 << 32) - 1, 1 << 40, 1 << 62, (1 << 63) - 1)
    for _ in range(rng.choice((1, 1, 1, 2, 5))):
        kind = rng.randrange(6)
        # Most of what can go wrong is before the data.
        at = rng.randrange(min(len(b), rng.choice((64, 2500, len(b)))))
        if kind == 0:
            del b[at:]
        elif kind == 1:
            b[at] ^= 1 << rng.randrange(8)
        elif kind == 2:
            v = rng.choice((*numbers, (1 << 64) - 1, (1 << 64) - 32))
            b[at : at + 8] = struct.pack("<Q", v)
        elif kind == 3:
            b[at : at + 4] = struct.pack("<I", rng.choice((*range(16), 0xFFFFFFFF, 0x7FFFFFFF)))
        elif kind == 4:  # a piece twice, or somewhere else
            piece = b[at : at + rng.randrange(1, 200)]
            to = rng.randrange(len(b))
            b[to : to + (len(piece) if rng.random() < 0.5 else 0)] = piece
        else:
            b[at : at + rng.randrange(1, 40)] = b""
        if not b:
            break
    return bytes(b)


def deep(depth: int) -> bytes:
    """A list in a list in a list ..."""
    head = b"GGUF" + struct.pack("<IQQ", 3, 0, 1) + struct.pack("<Q", 1) + b"k"
    return head + struct.pack("<I", 9) + struct.pack("<IQ", 9, 1) * depth + bytes(64)


def fuzz(exe: Path, tmp: Path, count: int, seed: int) -> None:
    small_gguf(tmp / "good.gguf")
    small_safetensors(tmp / "good.safetensors")
    good = {s: (tmp / f"good.{s}").read_bytes() for s in ("gguf", "safetensors")}
    for s, data in good.items():
        cut = tmp / f"cut.{s}"
        cut.write_bytes(data[:-100])
        out = run(exe, cut, "touch")
        check("Was the download interrupted?" in out, f"half a download of {s}: {out}")
    said: Counter[str] = Counter()

    def one(i: int) -> tuple[str, str]:
        rng = random.Random(seed * 1000003 + i)
        suffix = "safetensors" if i % 4 == 3 else "gguf"
        data = damage(good[suffix], rng) if i >= 3 else deep((10, 1000, 100000)[i])
        path = tmp / f"bad{i}.{suffix if i >= 3 else 'gguf'}"
        path.write_bytes(data)
        try:
            out = run(exe, path, "touch", timeout=2)
        except subprocess.TimeoutExpired:
            out = "more than 2 seconds"
        except RuntimeError as e:
            out = str(e)
        if re.match(r"(E06\d\d: .|ok )", out):
            path.unlink()
            return out[:5], ""
        keep = ROOT / "target" / "scepter" / "llm" / path.name
        keep.write_bytes(data)
        return "bad", f"damaged file {i} (seed {seed}), kept as {keep}: {out[:300]}"

    with ThreadPoolExecutor(2) as pool:
        for code, problem in pool.map(one, range(count)):
            said[code.strip()] += 1
            check(problem == "", problem)
    print(f"fuzz: {count} damaged files:", ", ".join(f"{k} {n}" for k, n in sorted(said.items())))


# ---- the models that are there ----


def config_of(text: str) -> dict[str, str]:
    """The fields of a printed LlmConfig."""
    return dict(re.findall(r"(\w+)=(\"[^\"]*\"|[^,)]+)", text))


def compare_config(exe: Path, folder: Path, files: list[Path], tmp: Path) -> None:
    """config.json as `transformers` reads it, and the metadata of the same model's GGUF files."""
    from transformers import AutoConfig, GraniteConfig

    j = json.loads((folder / "config.json").read_text(encoding="utf-8"))
    more: dict[str, float | int] = {}
    if j.get("hidden_act") == "fatrelu":  # MiniCPM: `transformers` does not know it (llm_big.py)
        c = GraniteConfig(**{k: v for k, v in j.items() if k not in ("hidden_act", "rope_scaling")})
        c.model_type = "minicpm"
        more = {
            "embedding_scale": j["scale_emb"],
            "residual_scale": j["scale_depth"] / j["num_hidden_layers"] ** 0.5,
            "logit_scale": j["hidden_size"] / j["dim_model_base"],
            "silent_below": j["hidden_act_param"],
        }
    else:
        c = AutoConfig.from_pretrained(folder)
        if c.model_type == "granitemoe":
            more = {
                "embedding_scale": c.embedding_multiplier,
                "residual_scale": c.residual_multiplier,
                "attention_scale": c.attention_multiplier,
                "logit_scale": c.logits_scaling,
                "experts": c.num_local_experts,
                "experts_used": c.num_experts_per_tok,
            }
    rope = dict(c.rope_parameters)
    kind = rope["rope_type"]
    want = {
        "arch": f'"{c.model_type}"',
        "vocab": c.vocab_size,
        "context": c.max_position_embeddings,
        "width": c.hidden_size,
        "layers": c.num_hidden_layers,
        "heads": c.num_attention_heads,
        "kv_heads": c.num_key_value_heads,
        "head_size": getattr(c, "head_dim", None) or c.hidden_size // c.num_attention_heads,
        "hidden": c.intermediate_size,
        "norm_eps": c.rms_norm_eps,
        "rope_base": rope["rope_theta"],
        "rope_scaling": '""' if kind == "default" else f'"{kind}"',
        "tied": c.tie_word_embeddings,
        **more,
    }

    def same(have: dict[str, str], what: str) -> None:
        for key, v in want.items():
            h = have.get(key, "nothing")
            number = key in ("norm_eps", "rope_base", "silent_below") or key.endswith("_scale")
            ok = abs(float(h) - v) <= 1e-6 * abs(v) if number else h == str(v)
            check(ok, f"{what}: {key} is {h} instead of {v}")

    said = run(exe, folder / "config.json", "config")
    if more:
        # The file of ProSparse does not even say what it is.
        want_error = "is supported in GGUF files only" if "model_type" in j else "E0605: "
        check(want_error in said, f"{folder.name}/config.json: {said[:200]}")
    else:
        same(config_of(said), f"{folder.name}/config.json")
    for f in files:
        run(exe, f, tmp / "c.txt")
        found = records(tmp / "c.txt")
        text = next(r[1] for r in found if r[0] == "config")
        # A file may have a matrix of its own for the output, although the model shares it.
        want["tied"] = ["tensor", "output.weight"] not in [r[:2] for r in found]
        same(config_of(text), f"{f.name}, its config")
    print(f"{folder.name}: the configuration, in config.json and {len(files)} GGUF files")


def opening(exe: Path, path: Path) -> tuple[float, float]:
    """Milliseconds to open a model, and the most megabytes of memory the program had."""
    import psutil

    p = subprocess.Popen(
        [str(exe), str(path), "time"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert p.stdin is not None and p.stderr is not None
    ms = float(p.stderr.readline())
    info = psutil.Process(p.pid).memory_info()
    p.stdin.write("\n")
    p.stdin.close()
    p.wait()
    # Pages of the file that were looked at count as well.
    return ms, getattr(info, "peak_wset", info.rss) / 1e6


def real(exe: Path, tmp: Path) -> None:
    files = sorted(MODELS.glob("*/*.gguf")) + sorted(MODELS.glob("*/*.safetensors"))
    if not files:
        print(f"skipped: no models in {MODELS} (python tools/download_models.py)")
    for path in files:
        compare: Callable[[Path, Path, Path, bool], str] = (
            compare_gguf if path.suffix == ".gguf" else compare_safetensors
        )
        print(f"{path.parent.name}/{path.name}:", compare(exe, path, tmp, False), flush=True)
    for folder in sorted(p.parent for p in MODELS.glob("*/config.json")):
        same_model = sorted((MODELS / f"{folder.name}-gguf").glob("*.gguf"))
        compare_config(exe, folder, same_model, tmp)
    if files:
        nothing = opening(exe, tmp / "small.gguf")[1]
        print("opening a file: best of 5, and memory more than for a file of 13 KB")
    for path in files:
        times, memory = zip(*(opening(exe, path) for _ in range(5)), strict=True)
        more = min(memory) - nothing
        size = path.stat().st_size / 1e6
        print(f"  {path.name:<44} {size:>5.0f} MB  {min(times):6.1f} ms  {more:5.1f} MB more")
        check(min(times) < 1000, f"{path.name}: {min(times):.0f} ms to open")
        check(more < 30, f"{path.name}: {more:.0f} MB more memory")


def endless(exe: Path) -> None:
    """A text that is longer than the memory: how well it is predicted, and its memory."""
    path = MODELS / "smollm2-135m-gguf" / "SmolLM2-135M-Instruct-Q8_0.gguf"
    text = MODELS / "texts" / "wikitext-2-raw" / "wiki.test.raw"
    if not (path.is_file() and text.is_file()):
        print("endless: skipped, the model or the text is not there (tools/llm_perplexity.py)")
        return
    values: dict[int, list[float]] = {}
    memory: list[int] = []
    for room in (8192, 1024):
        rows = [r.split() for r in run(exe, path, text, 7200, room, 4).splitlines()]
        values[room] = [float(r[1]) for r in rows if r[0].isdigit()]
        memory = [int(v) for r in rows if r[0] == "memory" for v in r[1:]]
        gone = next(int(r[1]) for r in rows if r[0] == "gone")
        check((gone > 5000) == (room == 1024), f"endless: {gone} tokens have gone")
    ratio = np.exp(np.mean(np.log(values[1024])) - np.mean(np.log(values[8192])))
    print(f"endless: with room for 1,024 tokens, {ratio:.2f} times the perplexity of 8,192;")
    print(f"         memory {memory[0]} MB when tokens begin to go, {memory[1]} MB at the end")
    # 1.08 on an i3-1215U, and 8 without turning the keys back.
    check(1.0 <= ratio < 1.15, f"endless: {ratio:.2f} times the perplexity")
    check(memory[1] <= memory[0] + 4, f"endless: the memory grows: {memory}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fuzz", type=int, default=1000)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--only", choices=["small", "fuzz", "tokens", "tiny", "real", "model", "guess"])
    ap.add_argument("--speed", action="store_true")
    ap.add_argument("--no-models", action="store_true", help="tokens: only what is made here")
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--quick", action="store_true")
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    exe = build("files", args.release)
    tokens = build("tokens", args.release)
    with tempfile.TemporaryDirectory(prefix="scepter llm ") as d:
        tmp = Path(d)
        small_gguf(tmp / "small.gguf")
        if args.only in (None, "small"):
            small(exe, tmp)
            products(build("small", args.release), tmp)
        if args.only in (None, "fuzz"):
            fuzz(exe, tmp, args.fuzz, args.seed)
        if args.only in (None, "tokens"):
            llm_tokens.small(tokens, tmp)
            llm_tokens.fuzz(tokens, tmp, max(args.fuzz // 4, 1), args.seed, damage)
            if not args.no_models:
                llm_tokens.real(tokens, tmp, args.speed)
        if args.only in (None, "tiny"):
            llm_tiny.test(tmp, max(args.fuzz // 4, 1), args.seed, damage)
        if args.only in (None, "guess"):
            llm_guess.test(build("guess", True), args.quick)
        if args.only in (None, "real"):
            real(exe, tmp)
        if args.only in (None, "model"):
            llm_logits.test(["smollm2-135m"] if args.quick else [], args.release)
            endless(build("endless", True))
    print("llm_test:", f"{len(failed)} failed" if failed else "all passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
