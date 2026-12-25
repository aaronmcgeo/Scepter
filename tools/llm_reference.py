"""What Hugging Face `transformers` computes for the prompts of tests/llm/reference/prompts.json.

    python tools/llm_reference.py smollm2-135m           compute the reference of a model, in f32
    python tools/llm_reference.py smollm2-135m --dump 3  every step of layer 3, for the first prompt
    python tools/llm_reference.py --small                sampling and positions, without a model

For a model it writes two things. tests/llm/reference/<model>.json goes into the repository: the
tokens of every prompt, the 48 tokens that follow when the most likely one is always taken, and a
few logits of each position. The complete logits of the first 20 prompts are large, so they go next
to the models. Both are read by tools/llm_logits.py.

The tokens come one at a time through the cache of `transformers`, as in a chat.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import llm_big
import torch
import transformers
from llm_common import MODELS, ROOT
from safetensors.torch import save_file

HERE = ROOT / "tests" / "llm" / "reference"
NEW = 48  # tokens after every prompt
COMPARED = 20  # prompts whose logits are compared
POSITIONS = 32
SAMPLES = 8
GROUP = 17


def sampled(position: int, vocab: int) -> list[int]:
    """The tokens whose logits are stored in the repository."""
    return [(position * 7919 + k * 104729) % vocab for k in range(SAMPLES)]


def large(name: str) -> Path:
    return MODELS / "reference" / name


def rows(name: str, model: torch.nn.Module) -> list[dict]:
    if name == llm_big.SPARSE:
        tokenizer = llm_big.tokenizer(name)
    else:
        tokenizer = transformers.AutoTokenizer.from_pretrained(MODELS / name)
    if name == llm_big.EXPERTS:  # the date of today is in its template
        ask = "strftime_now('%B %d, %Y')"
        tokenizer.chat_template = tokenizer.chat_template.replace(ask, "'December 24, 2026'")
    large(name).mkdir(parents=True, exist_ok=True)
    prompts = json.loads((HERE / "prompts.json").read_text(encoding="utf-8"))
    texts = []
    for p in prompts:
        text = p["text"]
        if p["kind"] == "chat" and name == llm_big.SPARSE:
            text = f"<用户>{text.strip()}<AI>"
        elif p["kind"] == "chat":
            messages = [{"role": "user", "content": text}]
            text = tokenizer.apply_chat_template(
                messages, tokenize=False, add_generation_prompt=True, date_string="24 Dec 2026"
            )
        # Only the sparse model wants its token for the start in front of every text.
        texts.append(tokenizer(text, add_special_tokens=name == llm_big.SPARSE)["input_ids"])
    if name in (llm_big.SPARSE, llm_big.EXPERTS):
        # In groups, because what the model remembers of 50 texts is too much next to its weights.
        answers = []
        for at in range(0, len(texts), GROUP):
            answers += all_at_once(model, texts[at : at + GROUP], COMPARED - at)
    else:
        answers = [one_by_one(model, ids) for ids in texts]
    out = []
    for i, (p, ids, (read, after)) in enumerate(zip(prompts, texts, answers, strict=True)):
        tops = [x if x.ndim == 2 else two(x) for x in after]
        greedy = [int(t[1, 0]) for t in tops]
        margin = min(float(t[0, 0] - t[0, 1]) for t in tops)
        row = {"kind": p["kind"], "ids": ids, "greedy": greedy, "margin": round(margin, 4)}
        if i < COMPARED:
            read, new = read[:POSITIONS].contiguous(), torch.stack(after[:POSITIONS])
            save_file({"read": read, "new": new}, large(name) / f"p{i:02}.safetensors")
            vocab = new.shape[1]
            for key, table in (("read", read), ("new", new)):
                row[key] = [
                    [round(float(table[at, t]), 4) for t in sampled(at, vocab)]
                    for at in range(table.shape[0])
                ]
        out.append(row)
        print(f"{i:3} {row['margin']:8.4f}  {tokenizer.decode(greedy)[:90]!r}", flush=True)
    return out


Answer = tuple[torch.Tensor, list[torch.Tensor]]


def one_by_one(model: torch.nn.Module, ids: list[int]) -> Answer:
    """The logits of a text, and those after it and after each of the likeliest tokens."""
    answer = model(torch.tensor([ids]), use_cache=True)
    read, cache = answer.logits[0].float(), answer.past_key_values
    after = [read[-1]]
    while len(after) < NEW:
        token = int(after[-1].argmax())
        answer = model(torch.tensor([[token]]), past_key_values=cache, use_cache=True)
        cache = answer.past_key_values
        after.append(answer.logits[0, -1].float())
    return read, after


def two(x: torch.Tensor) -> torch.Tensor:
    """The two largest numbers and where they were: [[number, number], [place, place]]."""
    top = x.topk(2)
    return torch.stack([top.values, top.indices.to(x.dtype)])


def all_at_once(model: torch.nn.Module, texts: list[list[int]], compared: int) -> list[Answer]:
    """The same for large models (tools/llm_big.py). The logits of the first texts are compared."""
    caches = [transformers.DynamicCache() for _ in texts]
    states = llm_big.together(model, texts, caches)
    # All positions of all texts would be too much for the memory; only some are compared.
    read = [
        llm_big.logits(model, x[:POSITIONS]) if i < compared else torch.zeros(0)
        for i, x in enumerate(states)
    ]
    ends = llm_big.logits(model, torch.stack([x[-1] for x in states]))
    out = [(r, [e]) for r, e in zip(read, ends.unbind(), strict=True)]
    for at in range(1, NEW):
        last = [[int(after[-1].argmax())] for _, after in out]
        ends = llm_big.logits(model, torch.cat(llm_big.together(model, last, caches)))
        for i, ((_, after), e) in enumerate(zip(out, ends.unbind(), strict=True)):
            if i >= compared:  # only the two likeliest are needed any more
                after[-1] = two(after[-1])
            after.append(e.clone())
        print(f"  token {at + 1} of {NEW}", flush=True)
    return out


def dump(name: str, model: torch.nn.Module, layer: int) -> None:
    """The result of every step of a layer, by the names that tests/llm/run.scep uses."""
    ids = json.loads((HERE / f"{name}.json").read_text(encoding="utf-8"))["prompts"][0]["ids"]
    block = model.model.layers[layer]
    steps: dict[str, torch.Tensor] = {}

    def keep(what: str):  # noqa: ANN202
        def hook(_m: torch.nn.Module, args: tuple, result: object) -> None:
            steps[what] = (result[0] if isinstance(result, tuple) else result).detach()

        return hook

    def before(_m: torch.nn.Module, args: tuple, kwargs: dict) -> None:
        steps["1 input"] = (args[0] if args else kwargs["hidden_states"]).detach()

    block.register_forward_pre_hook(before, with_kwargs=True)
    for what, m in (
        ("2 attention norm", block.input_layernorm),
        ("3 queries", block.self_attn.q_proj),
        ("4 keys", block.self_attn.k_proj),
        ("5 values", block.self_attn.v_proj),
        ("6 attention", block.self_attn),
        ("7 feed-forward norm", block.post_attention_layernorm),
        ("8 feed-forward", block.mlp if hasattr(block, "mlp") else block.block_sparse_moe),
        ("9 output", block),
    ):
        m.register_forward_hook(keep(what))
    model(torch.tensor([ids]))
    path = large(name) / f"layer{layer}.safetensors"
    save_file({k: v.reshape(len(ids), -1).float().contiguous() for k, v in steps.items()}, path)
    print(f"wrote {path}")


def small() -> None:
    """tests/llm/reference/small.json: which tokens the options of sampling leave over, with which
    probabilities, and how fast the pairs of a head turn."""
    rng = torch.Generator().manual_seed(20261224)
    tables = [(torch.randn(60, generator=rng) * k).round(decimals=3) for k in (1.0, 4.0, 12.0)]
    tables.append(torch.tensor([1.0, 3.0, 3.0, 0.0, 3.0, -2.0]))  # equal ones
    before = [3, 7, 7, 12, 59, 3, 0]
    cases = []
    for t in (0.2, 0.7, 1.0, 1.8):
        for k, p, m, r in (
            (0, 1.0, 0.0, 1.0),
            (5, 1.0, 0.0, 1.0),
            (0, 0.9, 0.0, 1.0),
            (0, 0.05, 0.0, 1.0),
            (0, 1.0, 0.1, 1.0),
            (40, 0.95, 0.05, 1.0),
            (0, 1.0, 0.0, 1.3),
            (10, 0.8, 0.02, 0.8),
        ):
            for i, table in enumerate(tables):
                ids = torch.tensor([[b for b in before if b < len(table)]])
                steps: list = []
                if r != 1.0:
                    steps.append(transformers.RepetitionPenaltyLogitsProcessor(r))
                steps.append(transformers.TemperatureLogitsWarper(t))
                if k > 0:
                    steps.append(transformers.TopKLogitsWarper(k))
                if p < 1.0:
                    steps.append(transformers.TopPLogitsWarper(p))
                if m > 0.0:
                    steps.append(transformers.MinPLogitsWarper(m))
                scores = table[None].double()
                for step in steps:
                    scores = step(ids, scores)
                left = torch.softmax(scores, -1)[0]
                order = sorted(
                    (j for j in range(len(table)) if left[j] > 0), key=lambda j: -left[j]
                )
                kept = {str(j): round(float(left[j]), 9) for j in order}
                options = {"temperature": t, "top_k": k, "top_p": p, "min_p": m, "penalty": r}
                cases.append({"table": i, **options, "kept": kept})
    speeds = {}
    for name in ("llama-3.2-1b", "qwen2.5-0.5b"):
        config = transformers.AutoConfig.from_pretrained(MODELS / name)
        kind = config.rope_parameters["rope_type"]
        if kind == "default":
            size = config.hidden_size // config.num_attention_heads
            places = torch.arange(0, size, 2).float() / size
            speed = 1.0 / config.rope_parameters["rope_theta"] ** places
        else:
            speed, _ = transformers.modeling_rope_utils.ROPE_INIT_FUNCTIONS[kind](config, "cpu")
        text = (MODELS / name / "config.json").read_text(encoding="utf-8")
        speeds[name] = {"config": json.loads(text), "speeds": [float(v) for v in speed]}
    out = {
        "transformers": transformers.__version__,
        "before": before,
        "tables": [[round(float(v), 3) for v in t] for t in tables],
        "positions": speeds,
        "cases": cases,
    }
    text = json.dumps({k: v for k, v in out.items() if k != "cases"})[:-1]
    text += ',\n"cases": [\n' + ",\n".join(json.dumps(c) for c in cases) + "\n]}\n"
    (HERE / "small.json").write_text(text, encoding="utf-8", newline="\n")
    print(f"{len(cases)} cases of sampling")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("model", nargs="?")
    parser.add_argument("--small", action="store_true")
    parser.add_argument("--dump", type=int, metavar="LAYER")
    args = parser.parse_args()
    torch.set_grad_enabled(False)
    if args.small:
        small()
        return
    if args.model in (llm_big.SPARSE, llm_big.EXPERTS):
        model = llm_big.load(args.model)
    else:
        model = transformers.AutoModelForCausalLM.from_pretrained(
            MODELS / args.model, dtype=torch.float32
        )
    model.eval()
    if args.dump is not None:
        large(args.model).mkdir(parents=True, exist_ok=True)
        dump(args.model, model, args.dump)
        return
    found = rows(args.model, model)
    head = {
        "model": args.model,
        "torch": torch.__version__,
        "transformers": transformers.__version__,
        "prompts": found,
    }
    text = json.dumps({k: v for k, v in head.items() if k != "prompts"}, indent=1)[:-2]
    text += ',\n "prompts": [\n' + ",\n".join(json.dumps(r) for r in found) + "\n]}\n"
    (HERE / f"{args.model}.json").write_text(text, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
