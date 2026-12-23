"""orb.nn, orb.optim and the losses against PyTorch, on a small GPT.

PyTorch makes the models and inputs and writes them to safetensors files; nn.scep loads them,
computes the output, the loss, all gradients and a few training steps, and writes its results;
this script compares.

    python tests/orb_vs_torch/nn.py [--release] [--no-fuse] [--backend c|llvm] [--gpu]
"""

from __future__ import annotations

import argparse
import math
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import torch
import torch.nn.functional as F
from safetensors.torch import load_file, save_file
from torch import nn

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from gpu_report import on_gpu  # noqa: E402

EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")


class RMSNorm(nn.Module):
    def __init__(self, size: int) -> None:
        super().__init__()
        self.weight = nn.Parameter(torch.ones(size))

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return x * torch.rsqrt((x * x).mean(-1, keepdim=True) + 1e-5) * self.weight


class Attention(nn.Module):
    def __init__(self, size: int, heads: int) -> None:
        super().__init__()
        self.c_attn = nn.Linear(size, 3 * size)
        self.c_proj = nn.Linear(size, size)
        self.heads = heads

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        b, t, c = x.shape
        q, k, v = (
            p.reshape(b, t, self.heads, c // self.heads).transpose(1, 2)
            for p in self.c_attn(x).split(c, -1)
        )
        y = F.scaled_dot_product_attention(q, k, v, is_causal=True)
        return self.c_proj(y.transpose(1, 2).reshape(b, t, c))


class Block(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.ln_1 = nn.LayerNorm(12)
        self.attn = Attention(12, 3)
        self.ln_2 = RMSNorm(12)
        self.up = nn.Linear(12, 24)
        self.down = nn.Linear(24, 12)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        x = x + self.attn(self.ln_1(x))
        return x + self.down(F.gelu(self.up(self.ln_2(x))))


class Gpt(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.wte = nn.Embedding(11, 12)
        self.wpe = nn.Embedding(8, 12)
        self.blocks = nn.ModuleList([Block(), Block()])
        self.ln_f = nn.LayerNorm(12)
        self.head = nn.Linear(12, 11, bias=False)

    def forward(self, ids: torch.Tensor) -> torch.Tensor:
        x = self.wte(ids) + self.wpe(torch.arange(ids.shape[1]))
        for b in self.blocks:
            x = b(x)
        return self.head(self.ln_f(x))


def cosine_lr(step: int, warmup: int, steps: int, top: float, low: float) -> float:
    if step < warmup:
        return top * (step + 1) / warmup
    part = (step - warmup) / (steps - warmup)
    return low + 0.5 * (top - low) * (1 + math.cos(math.pi * part))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--no-fuse", action="store_true")
    ap.add_argument("--backend")
    ap.add_argument("--gpu", action="store_true")
    ap.add_argument("--guard", action="store_true", help="stop at accesses outside of a buffer")
    args = ap.parse_args()
    if args.guard:
        os.environ["SCEPTER_CFLAGS"] = "-DSCT_GUARD"
    torch.manual_seed(5)
    model = Gpt()
    ids = torch.randint(0, 11, (3, 7))
    target = torch.randint(0, 11, (21,))
    x, y = torch.randn(6, 5), torch.randn(6, 3)
    line = nn.Linear(5, 3)
    want: dict[str, torch.Tensor] = {}
    flags = [f for f, on in (("--release", args.release), ("--no-fuse", args.no_fuse)) if on]
    if args.backend:
        flags += ["--backend", args.backend]
    with tempfile.TemporaryDirectory(prefix="orb-nn-", delete=not os.environ.get("KEEP")) as d:
        save_file(model.state_dict(), f"{d}/gpt.safetensors", metadata={"format": "pt"})
        save_file(line.state_dict(), f"{d}/linear.safetensors")
        save_file({"ids": ids, "target": target, "x": x, "y": y}, f"{d}/inputs.safetensors")

        want["logits"] = model(ids).detach()
        # A large eps: the gradient of a key bias is only rounding noise, which Adam would amplify.
        opt = torch.optim.AdamW(model.parameters(), lr=0.01, weight_decay=0.1, eps=1e-4)
        for step in range(4):
            opt.param_groups[0]["lr"] = cosine_lr(step, 2, 6, 0.01, 0.001)
            opt.zero_grad()
            loss = F.cross_entropy(model(ids).reshape(21, -1), target)
            loss.backward()
            want[f"loss{step}"] = loss.detach()
            if step == 0:
                want |= {f"grad.{n}": p.grad.clone() for n, p in model.named_parameters()}
            torch.nn.utils.clip_grad_norm_(model.parameters(), 0.5)
            opt.step()
        want |= {f"adamw.{n}": p.detach() for n, p in model.named_parameters()}
        sgd = torch.optim.SGD(line.parameters(), lr=0.1, momentum=0.9, weight_decay=0.01)
        for _ in range(5):
            sgd.zero_grad()
            F.mse_loss(line(x), y).backward()
            sgd.step()
        want |= {f"sgd.{n}": p.detach() for n, p in line.named_parameters()}

        cmd = [str(EXE), "run", *flags, str(Path(__file__).with_suffix(".scep")), "--", d]
        cmd.append("gpu" if args.gpu else "cpu")
        env = os.environ | {"SCEPTER_GPU_REPORT": "1"}
        r = subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT, env=env)
        if r.returncode != 0:
            print(f"exit code {r.returncode}", r.stdout + r.stderr)
            return 1
        got = load_file(f"{d}/out.safetensors")
    bad = 0
    if args.gpu and not on_gpu([r.stderr], 1500):
        bad += 1
    if r.stdout.split() != ["8", "hold", "45", "4"]:
        print("the data functions printed", r.stdout)
        bad += 1
    drop = got.pop("dropout")
    if abs(drop[0].item() - 1) > 0.02 or abs(drop[1].item() - 0.3) > 0.01:
        print("dropout: mean and dropped part", drop.tolist())
        bad += 1
    if set(got) != set(want):
        print("different names:", sorted(set(got) ^ set(want)))
        bad += 1
    worst = 0.0
    for name in sorted(set(got) & set(want)):
        g, w = got[name], want[name]
        tolerance = 1e-3 if name.startswith("adamw") else 1e-4 if args.gpu else 5e-5
        error = float("inf") if g.shape != w.shape else (g - w).abs().max().item()
        worst = max(worst, error / tolerance)
        if not error <= tolerance:
            print(f"{name}: off by {error:.3g} {tuple(g.shape)} {tuple(w.shape)}")
            bad += 1
    label = " ".join(flags + (["--gpu"] if args.gpu else ["--guard"] if args.guard else []))
    agree = f"{len(want) - bad}/{len(want)} tensors agree"
    print(f"orb_vs_torch nn {label}: {agree} (worst error {worst:.2g} of the tolerance)")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
