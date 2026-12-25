"""The two models of docs/llm/sparse.md in PyTorch, as the reference for Scepter.

Their weights have 2.7 GB as bf16 and would have 5.4 GB as f32, which is too much for a laptop with
8 GB. So the weights stay bf16, and each matrix becomes f32 just before it is used: every number is
computed in f32, as in tools/llm_reference.py. `together` goes through the layers with many texts
at once, so that a matrix has to become f32 only once for all of them.

ProSparse-MiniCPM-1B comes with Python code of its own, which is not run. It computes the same as
Granite in `transformers`, with other constants and another activation: numbers below 0.03 become 0.
"""

from __future__ import annotations

import json
import math

import torch
import transformers
from llm_common import MODELS

SPARSE, EXPERTS = "prosparse-1b", "granite-1b-a400m"
_linear = torch.nn.functional.linear
_room = torch.empty(0)


def _linear_f32(x: torch.Tensor, w: torch.Tensor, bias: torch.Tensor | None = None) -> torch.Tensor:
    # Always in the same memory: new memory for every matrix takes longer than all the rest.
    global _room
    if w.dtype == torch.float32:  # `together` has done it already
        return _linear(x.float(), w, bias)
    if _room.numel() < w.numel():
        _room = torch.empty(w.numel())
    wide = _room[: w.numel()].view(w.shape).copy_(w)
    return _linear(x.float(), wide, None if bias is None else bias.float())


class Threshold(torch.nn.Module):
    """FATReLU: numbers below `least` become 0."""

    def __init__(self, least: float) -> None:
        super().__init__()
        self.least = least

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return torch.where(x >= self.least, x, torch.zeros_like(x))


def _sparse() -> torch.nn.Module:
    folder = MODELS / SPARSE
    c = json.loads((folder / "config.json").read_text(encoding="utf-8"))
    config = transformers.GraniteConfig(
        vocab_size=c["vocab_size"],
        hidden_size=c["hidden_size"],
        intermediate_size=c["intermediate_size"],
        num_hidden_layers=c["num_hidden_layers"],
        num_attention_heads=c["num_attention_heads"],
        num_key_value_heads=c["num_key_value_heads"],
        max_position_embeddings=c["max_position_embeddings"],
        rms_norm_eps=c["rms_norm_eps"],
        rope_parameters={"rope_type": "default", "rope_theta": 10000.0},
        hidden_act="relu",
        tie_word_embeddings=True,
        bos_token_id=1,
        eos_token_id=2,
        embedding_multiplier=float(c["scale_emb"]),
        residual_multiplier=c["scale_depth"] / math.sqrt(c["num_hidden_layers"]),
        attention_multiplier=1 / math.sqrt(c["hidden_size"] // c["num_attention_heads"]),
        logits_scaling=c["hidden_size"] / c["dim_model_base"],
        dtype=torch.bfloat16,
    )
    # `weights_only`: a file of PyTorch can contain any program otherwise.
    w = torch.load(folder / "pytorch_model.bin", map_location="cpu", weights_only=True, mmap=True)
    with torch.device("meta"):
        model = transformers.GraniteForCausalLM(config)
    missing, extra = model.load_state_dict(w, strict=False, assign=True)
    assert set(missing) <= {"lm_head.weight"} and set(extra) <= {"lm_head.weight"}, (missing, extra)
    if "lm_head.weight" in w and not torch.equal(
        w["lm_head.weight"], w["model.embed_tokens.weight"]
    ):
        raise SystemExit("the output has a matrix of its own")
    model.tie_weights()
    rotary = type(model.model.rotary_emb)(config)  # its numbers are computed, not loaded
    model.model.rotary_emb = rotary
    for layer in model.model.layers:
        layer.mlp.act_fn = Threshold(c["hidden_act_param"])
    return model


def load(name: str) -> torch.nn.Module:
    if name == SPARSE:
        model = _sparse()
    else:
        model = transformers.AutoModelForCausalLM.from_pretrained(
            MODELS / name, dtype=torch.bfloat16
        )
        # The other ways to compute experts do not go through `linear`, and would do it in bf16.
        model.config._experts_implementation = "eager"
    torch.nn.functional.linear = _linear_f32
    words = model.model.embed_tokens
    words.register_forward_hook(lambda _m, _a, out: out.float())
    return model.eval()


def tokenizer(name: str) -> transformers.PreTrainedTokenizerFast:
    return transformers.PreTrainedTokenizerFast(
        tokenizer_file=str(MODELS / name / "tokenizer.json")
    )


def together(
    model: torch.nn.Module, texts: list[list[int]], caches: list[transformers.DynamicCache]
) -> list[torch.Tensor]:
    """What comes out of the last layer for the next tokens of each text."""
    inner = model.model
    states, places = [], []
    for ids, cache in zip(texts, caches, strict=True):
        x = inner.embed_tokens(torch.tensor([ids])) * inner.embedding_multiplier
        before = cache.get_seq_length()
        at = torch.arange(before, before + len(ids))[None]
        states.append(x)
        places.append(inner.rotary_emb(x, position_ids=at))
    for layer in inner.layers:
        kept = {name: w.data for name, w in layer.named_parameters()}
        for w in layer.parameters():
            w.data = w.data.float()
        # What a layer of Granite does. Attention is for each text alone (without a mask, several
        # new tokens only see those before them). The rest looks at every token alone, so all texts
        # go at once.
        scale = layer.residual_multiplier
        for i, cache in enumerate(caches):
            seen = layer.self_attn(
                hidden_states=layer.input_layernorm(states[i]),
                attention_mask=None,
                cache=cache,
                position_embeddings=places[i],
            )[0]
            states[i] = states[i] + seen * scale
        x = torch.cat(states, 1)
        think = layer.mlp if hasattr(layer, "mlp") else layer.block_sparse_moe
        x = x + think(layer.post_attention_layernorm(x)) * scale
        states = list(x.split([len(t) for t in texts], 1))
        for name, w in layer.named_parameters():
            w.data = kept[name]
    return [inner.norm(x)[0] for x in states]


def logits(model: torch.nn.Module, x: torch.Tensor) -> torch.Tensor:
    return model.lm_head(x) / model.config.logits_scaling
