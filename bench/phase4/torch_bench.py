"""The PyTorch half of the Phase 4 benchmarks: the same models, batches and optimizer settings
as the Scepter programs next to it. Prints one JSON object per line with every timing.

    python bench/phase4/torch_bench.py matmul|mlp|gpt --threads 8 [--steps 30] [--compile] [--large]

Attention is `F.scaled_dot_product_attention` with `is_causal=True`: PyTorch's own fused
implementation, not one written out. --compile: the model goes through `torch.compile` with its
standard settings, which needs a C++ compiler (on Windows: Microsoft's). --large: a GPT with 25
million parameters instead of 1.8, and 4 texts at once instead of 16.
"""

from __future__ import annotations

import argparse
import json
import time
from collections.abc import Callable

import torch
import torch.nn.functional as F
from torch import nn


class Attention(nn.Module):
    def __init__(self, size: int, heads: int) -> None:
        super().__init__()
        self.c_attn = nn.Linear(size, 3 * size)
        self.c_proj = nn.Linear(size, size)
        self.heads = heads

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        b, t, c = x.shape
        q, k, v = (
            p.view(b, t, self.heads, c // self.heads).transpose(1, 2)
            for p in self.c_attn(x).split(c, -1)
        )
        y = F.scaled_dot_product_attention(q, k, v, is_causal=True)
        return self.c_proj(y.transpose(1, 2).reshape(b, t, c))


class Block(nn.Module):
    def __init__(self, size: int, heads: int) -> None:
        super().__init__()
        self.ln_1 = nn.LayerNorm(size)
        self.attn = Attention(size, heads)
        self.ln_2 = nn.LayerNorm(size)
        self.up = nn.Linear(size, 4 * size)
        self.down = nn.Linear(4 * size, size)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = x + self.attn(self.ln_1(x))
        return x + self.down(F.gelu(self.up(self.ln_2(x))))


class Gpt(nn.Module):
    def __init__(self, vocab: int, context: int, size: int, heads: int, layers: int) -> None:
        super().__init__()
        self.wte = nn.Embedding(vocab, size)
        self.wpe = nn.Embedding(context, size)
        self.blocks = nn.ModuleList(Block(size, heads) for _ in range(layers))
        self.ln_f = nn.LayerNorm(size)
        self.head = nn.Linear(size, vocab, bias=False)

    def forward(self, ids: torch.Tensor) -> torch.Tensor:
        x = self.wte(ids) + self.wpe(torch.arange(ids.shape[1]))
        for b in self.blocks:
            x = b(x)
        return self.head(self.ln_f(x))


def report(name: str, steps: int, run: Callable[[], object], warm: int = 5) -> None:
    ms = []
    for k in range(steps + warm):
        t = time.perf_counter()
        run()
        if k >= warm:
            ms.append((time.perf_counter() - t) * 1000)
    print(json.dumps({"name": name, "ms": ms}), flush=True)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["matmul", "mlp", "gpt"])
    ap.add_argument("--threads", type=int, required=True)
    ap.add_argument("--steps", type=int, default=30)
    ap.add_argument("--compile", action="store_true")
    ap.add_argument("--large", action="store_true")
    args = ap.parse_args()
    torch.set_num_threads(args.threads)
    torch.manual_seed(1)
    if args.what == "matmul":
        for n in (256, 512, 1024):
            a, b = torch.randn(n, n), torch.randn(n, n)
            report(f"matmul_{n}", args.steps, lambda a=a, b=b: a @ b)
        return
    if args.what == "mlp":
        model = nn.Sequential(
            nn.Linear(784, 512), nn.ReLU(), nn.Linear(512, 512), nn.ReLU(), nn.Linear(512, 10)
        )
        x, y = torch.randn(128, 784), torch.randint(0, 10, (128,))
        opt = torch.optim.AdamW(model.parameters(), lr=1e-3)

        def loss() -> torch.Tensor:
            return F.cross_entropy(model(x), y)
    else:
        model = Gpt(65, 128, 512, 8, 8) if args.large else Gpt(65, 128, 192, 6, 4)
        size = (4 if args.large else 16, 128)
        x, y = torch.randint(0, 65, size), torch.randint(0, 65, size)
        opt = torch.optim.AdamW(model.parameters(), lr=1e-3)

        def loss() -> torch.Tensor:
            return F.cross_entropy(model(x).view(-1, 65), y.view(-1))

    if args.compile:
        model.compile()

    def train() -> float:
        opt.zero_grad(set_to_none=True)
        value = loss()
        value.backward()
        opt.step()
        return value.item()

    report(f"{args.what}_train", args.steps, train)
    with torch.no_grad():
        report(f"{args.what}_infer", args.steps, lambda: model(x))


if __name__ == "__main__":
    main()
