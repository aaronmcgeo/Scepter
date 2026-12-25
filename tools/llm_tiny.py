"""Very small language models with random weights, made here, for tests without downloads.

`Tiny` computes what they answer with NumPy, written from the formulas, one position after
the other, so that it shares nothing with stdlib/orb/llm. `save` writes them in both formats.
"""

from __future__ import annotations

import json
import random
import re
from collections import Counter
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import gguf
import llm_tokens
import numpy as np
from llm_common import build, check, run
from safetensors.numpy import save_file

LAYER = {
    "self_attn.q_proj": "attn_q",
    "self_attn.k_proj": "attn_k",
    "self_attn.v_proj": "attn_v",
    "self_attn.o_proj": "attn_output",
    "mlp.gate_proj": "ffn_gate",
    "mlp.up_proj": "ffn_up",
    "mlp.down_proj": "ffn_down",
    "input_layernorm": "attn_norm",
    "post_attention_layernorm": "ffn_norm",
}
WHOLE = {"model.embed_tokens": "token_embd", "model.norm": "output_norm", "lm_head": "output"}


class Tiny:
    """`arch`: llama (with Llama 3's slower positions and a matrix for the output) or qwen2."""

    def __init__(self, arch: str, vocab: int, seed: int) -> None:
        self.arch, self.vocab = arch, vocab
        self.width, self.layers, self.hidden = 48, 2, 64
        self.heads, self.groups = 6, 2
        self.size = 8
        self.eps, self.base = 1e-5, 10000.0
        rng = np.random.default_rng(seed)

        def random_matrix(rows: int, columns: int) -> np.ndarray:
            return (rng.standard_normal((rows, columns)) / np.sqrt(columns)).astype(np.float32)

        w: dict[str, np.ndarray] = {}
        w["model.embed_tokens.weight"] = random_matrix(vocab, self.width) * 4
        out, few = self.heads * self.size, self.groups * self.size
        for i in range(self.layers):
            p = f"model.layers.{i}."
            for name, rows, columns in (
                ("self_attn.q_proj", out, self.width),
                ("self_attn.k_proj", few, self.width),
                ("self_attn.v_proj", few, self.width),
                ("self_attn.o_proj", self.width, out),
                ("mlp.gate_proj", self.hidden, self.width),
                ("mlp.up_proj", self.hidden, self.width),
                ("mlp.down_proj", self.width, self.hidden),
            ):
                w[f"{p}{name}.weight"] = random_matrix(rows, columns) * 2
                if arch == "qwen2" and name[-6:] in ("q_proj", "k_proj", "v_proj"):
                    w[f"{p}{name}.bias"] = random_matrix(1, rows)[0]
            for name in ("input_layernorm", "post_attention_layernorm"):
                w[f"{p}{name}.weight"] = 1 + random_matrix(1, self.width)[0]
        w["model.norm.weight"] = 1 + random_matrix(1, self.width)[0]
        if arch == "llama":
            w["lm_head.weight"] = random_matrix(vocab, self.width) * 4
        self.w = w
        plain = 1.0 / self.base ** (np.arange(0, self.size, 2) / self.size)
        self.slower = np.ones(self.size // 2)
        if arch == "llama":  # factor 8, from 1 to 4 turns in 128 positions
            for i, v in enumerate(plain):
                turns = 128 * v / (2 * np.pi)
                if turns < 1:
                    self.slower[i] = 8
                elif turns <= 4:
                    part = (turns - 1) / 3
                    self.slower[i] = 1 / ((1 - part) / 8 + part)
        self.speed = plain / self.slower

    def norm(self, x: np.ndarray, weight: np.ndarray) -> np.ndarray:
        return x / np.sqrt((x * x).mean() + self.eps) * weight

    def turn(self, x: np.ndarray, position: int) -> np.ndarray:
        """As complex numbers: number i belongs to number i + half."""
        half = self.size // 2
        z = (x[..., :half] + 1j * x[..., half:]) * np.exp(1j * self.speed * position)
        return np.concatenate([z.real, z.imag], -1)

    def answer(self, tokens: list[int], count: int) -> list[int]:
        """The likeliest tokens after these."""
        w = {k: v.astype(np.float64) for k, v in self.w.items()}
        past: list[tuple[list, list]] = [([], []) for _ in range(self.layers)]
        out: list[int] = []
        todo = list(tokens)
        position = 0
        while len(out) < count:
            x = w["model.embed_tokens.weight"][todo.pop(0)]
            for i, (keys, values) in enumerate(past):

                def apply(name: str, v: np.ndarray, i: int = i) -> np.ndarray:
                    bias = w.get(f"model.layers.{i}.{name}.bias", 0)
                    return w[f"model.layers.{i}.{name}.weight"] @ v + bias

                y = self.norm(x, w[f"model.layers.{i}.input_layernorm.weight"])
                q = self.turn(apply("self_attn.q_proj", y).reshape(self.heads, -1), position)
                keys.append(
                    self.turn(apply("self_attn.k_proj", y).reshape(self.groups, -1), position)
                )
                values.append(apply("self_attn.v_proj", y).reshape(self.groups, -1))
                heads = []
                for h in range(self.heads):
                    g = h * self.groups // self.heads
                    s = np.array([k[g] @ q[h] for k in keys]) / np.sqrt(self.size)
                    p = np.exp(s - s.max())
                    heads.append(sum(a * v[g] for a, v in zip(p / p.sum(), values, strict=True)))
                x = x + apply("self_attn.o_proj", np.concatenate(heads))
                y = self.norm(x, w[f"model.layers.{i}.post_attention_layernorm.weight"])
                gate = apply("mlp.gate_proj", y)
                x = x + apply("mlp.down_proj", gate / (1 + np.exp(-gate)) * apply("mlp.up_proj", y))
            position += 1
            if not todo:
                head = w.get("lm_head.weight", w["model.embed_tokens.weight"])
                out.append(int((head @ self.norm(x, w["model.norm.weight"])).argmax()))
                todo.append(out[-1])
        return out

    # ---- files ----

    def config(self) -> dict:
        c = {
            "model_type": self.arch,
            "vocab_size": self.vocab,
            "max_position_embeddings": 512,
            "hidden_size": self.width,
            "num_hidden_layers": self.layers,
            "num_attention_heads": self.heads,
            "num_key_value_heads": self.groups,
            "intermediate_size": self.hidden,
            "rms_norm_eps": self.eps,
            "rope_theta": self.base,
            "tie_word_embeddings": self.arch != "llama",
        }
        if self.arch == "llama":
            c["rope_scaling"] = {
                "rope_type": "llama3",
                "factor": 8.0,
                "low_freq_factor": 1.0,
                "high_freq_factor": 4.0,
                "original_max_position_embeddings": 128,
            }
        return c

    def save(self, folder: Path, tokenizer: str, rules: str, change: Change | None = None) -> None:
        """`change` can take something away or make it wrong, for the tests of errors."""
        weights = dict(self.w)
        if change is not None:
            change(weights)
        folder.mkdir(parents=True, exist_ok=True)
        save_file(weights, folder / "model.safetensors")
        (folder / "config.json").write_text(json.dumps(self.config()), encoding="utf-8")
        (folder / "tokenizer.json").write_text(tokenizer, encoding="utf-8", newline="\n")

        def more(w: gguf.GGUFWriter) -> None:
            w.add_context_length(512)
            w.add_embedding_length(self.width)
            w.add_block_count(self.layers)
            w.add_feed_forward_length(self.hidden)
            w.add_head_count(self.heads)
            w.add_head_count_kv(self.groups)
            w.add_key_length(self.size)
            w.add_layer_norm_rms_eps(self.eps)
            w.add_rope_freq_base(self.base)
            if self.arch == "llama":
                w.add_tensor("rope_freqs.weight", self.slower.astype(np.float32))
            for name, v in weights.items():
                stem, kind = name.rsplit(".", 1)
                if stem in WHOLE:
                    w.add_tensor(f"{WHOLE[stem]}.{kind}", v)
                    continue
                _, _, i, part = stem.split(".", 3)
                if self.arch == "llama" and part in ("self_attn.q_proj", "self_attn.k_proj"):
                    # llama.cpp keeps the two numbers of a pair next to each other.
                    heads = v.shape[0] // self.size
                    pairs = v.reshape(heads, 2, self.size // 2, *v.shape[1:])
                    v = pairs.swapaxes(1, 2).reshape(v.shape)
                w.add_tensor(f"blk.{i}.{LAYER[part]}.{kind}", v)

        llm_tokens.as_gguf(tokenizer, rules, folder / "model.gguf", self.arch, more)


Change = Callable[[dict[str, np.ndarray]], None]


def make(folder: Path) -> None:
    """One very small model in `folder`."""
    tokenizer = llm_tokens.small_tokenizer("llama-bpe", llm_tokens.texts()[:500])
    j = json.loads(tokenizer)
    vocab = len(set(j["model"]["vocab"].values()) | {a["id"] for a in j["added_tokens"]})
    Tiny("llama", vocab, 1).save(folder, tokenizer, "llama-bpe")


def test(tmp: Path, count: int, seed: int, damage: Callable[[bytes, random.Random], bytes]) -> None:
    exe = build("run", False)
    cases = llm_tokens.texts()[:500]
    good: dict[str, bytes] = {}
    for arch, rules in (("llama", "llama-bpe"), ("qwen2", "qwen2")):
        tokenizer = llm_tokens.small_tokenizer(rules, cases)
        j = json.loads(tokenizer)
        vocab = len(set(j["model"]["vocab"].values()) | {a["id"] for a in j["added_tokens"]})
        m = Tiny(arch, vocab, seed)
        folder = tmp / arch
        m.save(folder, tokenizer, rules)
        rng = random.Random(seed)
        prompts = [[rng.randrange(vocab) for _ in range(n)] for n in (1, 5, 6, 7, 30, 49, 100)]
        want = [m.answer(p, 30) for p in prompts]
        lines = (
            " ".join(map(str, p)) + "|" + " ".join(map(str, a)) + "\n"
            for p, a in zip(prompts, want, strict=True)
        )
        (tmp / "prompts.txt").write_text("".join(lines), encoding="utf-8", newline="\n")
        for file in ("model.safetensors", "model.gguf"):
            rows = run(exe, folder / file, "greedy", tmp / "prompts.txt").splitlines()
            check([json.loads(r) for r in rows] == want, f"tiny {arch}, {file}: {rows} not {want}")
        good[arch] = (folder / "model.gguf").read_bytes()
        broken(exe, m, tmp / "broken", tokenizer, rules)
    print("tiny: Llama and Qwen2 with random weights, from both formats: the tokens are right")
    fuzz(exe, tmp, good, count, seed, damage)


def broken(exe: Path, m: Tiny, folder: Path, tokenizer: str, rules: str) -> None:
    """Models that cannot work say why."""

    def lose(w: dict[str, np.ndarray]) -> None:
        del w["model.layers.1.mlp.up_proj.weight"]

    def shrink(w: dict[str, np.ndarray]) -> None:
        w["model.layers.0.self_attn.k_proj.weight"] = w["model.layers.0.self_attn.k_proj.weight"][
            :8
        ]

    def vocabulary(w: dict[str, np.ndarray]) -> None:
        for name in ("model.embed_tokens.weight", "lm_head.weight"):
            if name in w:
                w[name] = w[name][:300]

    for change, words in (
        (lose, "has no tensor"),
        (shrink, r"is \[8, 48\], not \[16, 48\]"),
        (vocabulary, r"(the tokenizer has \d+ tokens, the network 300|is \[300, 48\], not)"),
    ):
        m.save(folder, tokenizer, rules, change)
        for file in ("model.safetensors", "model.gguf"):
            try:
                said = run(exe, folder / file, "say", "a", 3)
            except RuntimeError as e:
                said = str(e)
            ok = said.startswith("exit code 1: E0608: ") and re.search(words, said) is not None
            check(ok, f"broken {m.arch}, {change.__name__}, {file}: {said[:200]}")


def fuzz(
    exe: Path,
    tmp: Path,
    good: dict[str, bytes],
    count: int,
    seed: int,
    damage: Callable[[bytes, random.Random], bytes],
) -> None:
    """Damaged models: an error, or an answer, but never a crash."""

    def one(i: int) -> tuple[str, str]:
        rng = random.Random(seed * 1000003 + i)
        path = tmp / f"model{i}.gguf"
        path.write_bytes(damage(good[rng.choice(list(good))], rng))
        try:
            run(exe, path, "say", "Once upon a time", 5, timeout=20)
            out = "an answer"
        except RuntimeError as e:
            out = str(e).removeprefix("exit code 1: ")
        except Exception as e:  # too slow
            out = f"{type(e).__name__}: {e}"
        ok = out == "an answer" or re.match(r"E06\d\d: ", out) is not None
        if ok:
            path.unlink()
        return out[:9] if ok else "bad", "" if ok else f"damaged model {path}: {out[:300]}"

    said: Counter[str] = Counter()
    with ThreadPoolExecutor(2) as pool:
        for code, problem in pool.map(one, range(count)):
            said[code.split(":")[0]] += 1
            check(not problem, problem)
    print(f"tiny: {count} damaged models:", ", ".join(f"{k} {n}" for k, n in sorted(said.items())))
