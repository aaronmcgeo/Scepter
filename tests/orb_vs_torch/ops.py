"""Every tensor operation of Scepter against PyTorch: results and gradients.

Each case below is one expression in Scepter and the same in PyTorch. This script writes programs
that compute all of them on seeded random inputs, runs them, and compares with what PyTorch
computes. Every case runs with sizes the compiler knows and with sizes it does not (`?`), in f32 and
in f64; in f64 the gradient is also compared with finite differences (inside the program).

    python tests/orb_vs_torch/ops.py [--release] [--no-fuse] [--backend c|llvm] [--gpu]
                                     [--only NAME] [--keep]

Exits 0 only if everything agrees.
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
import tempfile
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

import torch
import torch.nn.functional as F

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from gpu_report import on_gpu  # noqa: E402

EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
Shape = tuple[int, ...]


@dataclass
class Case:
    name: str
    shapes: list[Shape]  # of the inputs a, b, c
    code: str  # Scepter; the inputs are a, b, c
    ref: Callable[..., torch.Tensor]
    index: list[int] | None = None  # which inputs hold positions (i64), and below which size
    below: int = 0
    low: float = -2.0
    high: float = 2.0
    grad: bool = True
    steps: bool = True  # compare with finite differences
    body: str = ""  # statements before the expression
    allow: dict[int, float] | None = None  # number of a result: times the usual tolerance


def c(name: str, shapes: list[Shape], code: str, ref: Callable, **kw) -> Case:
    return Case(name, shapes, code, ref, **kw)


POS = {"low": 0.2, "high": 3.0}
B = (3, 4)

CASES = [
    # elementwise, one input
    c("exp", [B], "a.exp()", torch.exp),
    c("log", [B], "a.log()", torch.log, **POS),
    c("sqrt", [B], "a.sqrt()", torch.sqrt, **POS),
    c("rsqrt", [B], "a.rsqrt()", torch.rsqrt, **POS),
    c("sin", [B], "a.sin()", torch.sin),
    c("cos", [B], "a.cos()", torch.cos),
    c("sin_far", [B], "a.sin()", torch.sin, low=-900.0, high=900.0),
    c("tanh", [(40, 7)], "a.tanh()", torch.tanh, low=-6.0, high=6.0),
    c("erf", [(40, 7)], "a.erf()", torch.erf, low=-4.0, high=4.0),
    c("abs", [B], "a.abs()", torch.abs),
    c("floor", [B], "a.floor()", torch.floor),
    c("neg", [B], "-a", torch.neg),
    # elementwise, two inputs, with every kind of broadcasting
    c("add", [B, B], "a + b", torch.add),
    c("add_row", [B, (4,)], "a + b", torch.add),
    c("add_col", [B, (3, 1)], "a + b", torch.add),
    c("add_both", [(3, 1, 5), (4, 1)], "a + b", torch.add),
    c("add_scalar_tensor", [B, ()], "a + b", torch.add),
    c("sub", [(4,), B], "a - b", torch.sub),
    c("mul", [B, (1, 4)], "a * b", torch.mul),
    c("div", [B, (4,)], "a / b", torch.div, **POS),
    c("div_number", [B], "a / 3.0 + 2.0 / (a + 5.0)", lambda a: a / 3 + 2 / (a + 5)),
    c("number_first", [B], "1.0 - a * 2.0", lambda a: 1 - a * 2),
    c("pow_2", [B], "a ** 2.0", lambda a: a**2),
    c("pow_3", [B], "a ** 3", lambda a: a**3),
    c("pow_half", [B], "a ** 0.5", lambda a: a**0.5, **POS),
    c("pow_number", [B], "a ** 1.7", lambda a: a**1.7, **POS),
    c("pow_tensor", [B, (4,)], "a ** b", torch.pow, **POS),
    c("maximum", [B, B], "a.maximum(b)", torch.maximum),
    c("minimum", [B, (4,)], "a.minimum(b)", torch.minimum),
    c("maximum_number", [B], "a.maximum(0.5)", lambda a: a.clamp(min=0.5)),
    c("maximum_ties", [B], "a.floor().maximum(a.floor()) + a", lambda a: a.floor() + a),
    c("compare", [B, B], "a.floor() < b.floor()", lambda a, b: (a.floor() < b.floor()).to(a.dtype)),
    c("equal", [B, B], "a.floor() == b.floor()", lambda a, b: (a.floor() == b.floor()).to(a.dtype)),
    c("where", [B, B, (4,)], "orb.where(a > 0.0, b, c)", lambda a, b, c: torch.where(a > 0, b, c)),
    c("where_number", [B], "orb.where(a > 0.0, a, 0.25)", lambda a: torch.where(a > 0, a, 0.25)),
    # reductions
    c("sum", [B], "a.sum()", torch.sum),
    c("sum_0", [(3, 4, 5)], "a.sum(0)", lambda a: a.sum(0)),
    c("sum_1", [(3, 4, 5)], "a.sum(1)", lambda a: a.sum(1)),
    c("sum_last", [(3, 4, 5)], "a.sum(-1)", lambda a: a.sum(-1)),
    c("sum_keep", [(3, 4, 5)], "a.sum(1, keepdim=True)", lambda a: a.sum(1, keepdim=True)),
    c("mean", [B], "a.mean()", torch.mean),
    c("mean_0", [(3, 4, 5)], "a.mean(0)", lambda a: a.mean(0)),
    c("mean_keep", [(3, 4, 5)], "a.mean(-1, keepdim=True)", lambda a: a.mean(-1, keepdim=True)),
    c("max", [B], "a.max()", torch.max),
    c("max_1", [(3, 4, 5)], "a.max(1)", lambda a: a.amax(1)),
    c("max_keep", [B], "a.max(0, keepdim=True)", lambda a: a.amax(0, keepdim=True)),
    c("min_last", [B], "a.min(-1)", lambda a: a.amin(-1)),
    c("max_ties", [B], "a.floor().max(1) + a.sum(1)", lambda a: a.floor().amax(1) + a.sum(1)),
    c("sum_big", [(70, 500)], "a.sum(0)", lambda a: a.sum(0)),
    c("mean_big", [(70, 500)], "a.mean()", torch.mean),
    c("argmax", [B], "a.argmax(1).to_f32().TO", lambda a: a.argmax(1).to(a.dtype), grad=False),
    # products
    c("matmul", [(3, 4), (4, 5)], "a @ b", torch.matmul),
    c("matmul_mv", [(3, 4), (4,)], "a @ b", torch.matmul),
    c("matmul_vm", [(4,), (4, 5)], "a @ b", torch.matmul),
    c("matmul_vv", [(4,), (4,)], "a @ b", torch.matmul),
    c("matmul_batch", [(2, 3, 4), (4, 5)], "a @ b", torch.matmul),
    c("matmul_batch_v", [(2, 3, 4), (4,)], "a @ b", torch.matmul),
    c("matmul_v_batch", [(4,), (2, 4, 3)], "a @ b", torch.matmul),
    c("matmul_batches", [(2, 3, 4), (2, 4, 5)], "a @ b", torch.matmul),
    c("matmul_stretch", [(2, 1, 3, 4), (6, 4, 5)], "a @ b", torch.matmul),
    c("matmul_big", [(130, 70), (70, 90)], "a @ b", torch.matmul, low=-1.0, high=1.0),
    c(
        "matmul_transposed",
        [(4, 3), (5, 4)],
        "a.transpose(0, 1) @ b.transpose(0, 1)",
        lambda a, b: a.T @ b.T,
    ),
    # views
    c("reshape", [(3, 4)], "a.reshape(2, 6) * 2.0", lambda a: a.reshape(2, 6) * 2),
    c("reshape_guess", [(3, 4)], "a.reshape(2, -1, 2)", lambda a: a.reshape(2, -1, 2)),
    c("reshape_view", [(3, 4)], "a.transpose(0, 1).reshape(6, 2)", lambda a: a.T.reshape(6, 2)),
    c("permute", [(2, 3, 4)], "a.permute(2, 0, 1)", lambda a: a.permute(2, 0, 1)),
    c("transpose", [(2, 3, 4)], "a.transpose(-2, -1).exp()", lambda a: a.transpose(-2, -1).exp()),
    c("expand", [(3, 1)], "a.expand(2, 3, 4)", lambda a: a.expand(2, 3, 4)),
    c("unsqueeze", [B], "a.unsqueeze(1).unsqueeze(-1)", lambda a: a.unsqueeze(1).unsqueeze(-1)),
    c("squeeze", [(3, 1, 4)], "a.squeeze(1)", lambda a: a.squeeze(1)),
    c("flatten", [(2, 3, 4)], "a.flatten(1)", lambda a: a.flatten(1)),
    c("slice", [(5, 4)], "a.slice(0, 1, 4)", lambda a: a[1:4]),
    c("slice_last", [(5, 4)], "a.slice(-1, 1, 3).exp()", lambda a: a[:, 1:3].exp()),
    c("select", [(5, 4)], "a.select(1, 2)", lambda a: a[:, 2]),
    c("index", [(5, 4)], "a[3] * a[0]", lambda a: a[3] * a[0]),
    c("concat", [B, (2, 4)], "orb.concat([a, b, a], 0)", lambda a, b: torch.cat([a, b, a], 0)),
    c("concat_last", [B, (3, 2)], "orb.concat([a, b], -1)", lambda a, b: torch.cat([a, b], -1)),
    c("stack", [B, B], "orb.stack([a, b * 2.0], 1)", lambda a, b: torch.stack([a, b * 2], 1)),
    # positions
    c(
        "gather",
        [(3, 5), (3, 2)],
        "a.gather(1, b)",
        lambda a, b: a.gather(1, b),
        index=[1],
        below=5,
    ),
    c(
        "gather_0",
        [(5, 3), (2, 3)],
        "a.gather(0, b)",
        lambda a, b: a.gather(0, b),
        index=[1],
        below=5,
    ),
    c(
        "scatter_add",
        [(3, 5), (3, 4), (3, 4)],
        "a.scatter_add(1, b, c)",
        lambda a, b, c: a.scatter_add(1, b, c),
        index=[1],
        below=5,
    ),
    c(
        "scatter_add_small",
        [(3, 5), (2, 3), (3, 4)],
        "a.scatter_add(1, b, c)",
        lambda a, b, c: a.scatter_add(1, b, c[:2, :3]),
        index=[1],
        below=5,
    ),
    c("take", [(5, 3), (2, 4)], "a.take(b)", lambda a, b: a[b], index=[1], below=5),
    # whole numbers
    c(
        "int_compare",
        [B, (4,), (3, 1)],
        "a + ((b < c) * 2 + (b >= c) * 4 + (b == c) * 8).TO",
        lambda a, b, c: a + ((b < c) * 2 + (b >= c) * 4 + (b == c) * 8),
        index=[1, 2],
        below=4,
    ),
    c(
        "int_ops",
        [B, (4,), (3, 4)],
        "a * (b * c - b + 3).maximum(c).TO",
        lambda a, b, c: a * torch.maximum(b * c - b + 3, c),
        index=[1, 2],
        below=9,
    ),
    c(
        "int_sum",
        [B, (3, 4)],
        "a * (b.sum(1, keepdim=True) + b.max(0)).TO",
        lambda a, b: a * (b.sum(1, keepdim=True) + b.amax(0)),
        index=[1],
        below=9,
    ),
    # other
    c("cast", [B], "a.to_f64().exp().TO", lambda a: a.double().exp().to(a.dtype)),
    c("detach", [B], "a * a.detach()", lambda a: a * a.detach(), steps=False),
    c("item", [B], "a * a.mean().item()", lambda a: a * a.mean()),
    c("size", [B], "a * (a.size(1) + a.numel() + a.ndim())", lambda a: a * (4 + 12 + 2)),
    c(
        "set_item",
        [B, (4,)],
        "x * a",
        lambda a, b: torch.stack([a[0], b * 2, a[2]]) * a,
        body="x = a\n    x[1] = b * 2.0",
    ),
    c(
        "set_twice",
        [B, (4,)],
        "x",
        lambda a, b: torch.stack([a[0] * 3, b * b, torch.full_like(b, 7)]),
        body="x = a * 3.0\n    x[1] = b\n    x[1] = b * x[1]\n    x[2] = 7.0",
    ),
    c(
        "noncontiguous",
        [(4, 3), (3, 4)],
        "a.transpose(0, 1) * b + a.transpose(0, 1).sum(0)",
        lambda a, b: a.T * b + a.T.sum(0),
    ),
    # chains that fuse
    c(
        "chain",
        [B, B, (4,)],
        "((a * b + c).tanh() - b).abs() * 0.5",
        lambda a, b, c: ((a * b + c).tanh() - b).abs() * 0.5,
    ),
    c("chain_sum", [B, B], "((a - b) * (a - b)).sum(1)", lambda a, b: ((a - b) ** 2).sum(1)),
    c(
        "chain_wide",
        [B, B, B],
        "a * b + b * c + a * c + (a + b) * (b + c) * (a - c) + a / (b * b + 3.0)",
        lambda a, b, c: a * b + b * c + a * c + (a + b) * (b + c) * (a - c) + a / (b * b + 3),
    ),
    c(
        "large",
        [(300, 400), (400,)],
        "(a * b).exp().mean(1)",
        lambda a, b: (a * b).exp().mean(1),
        low=-1.0,
        high=1.0,
    ),
    # control flow
    c(
        "loop",
        [B, (4, 4)],
        "x",
        lambda a, b: a @ b @ b @ b,
        low=-1.0,
        high=1.0,
        body="x = a\n    for i in range(3):\n        x = x @ b",
    ),
    c(
        "loop_tanh",
        [B, (4, 4)],
        "x + a",
        lambda a, b: ((a @ b).tanh() @ b).tanh() + a,
        body="x = a\n    for i in range(2):\n        x = (x @ b).tanh()",
    ),
    c(
        "branch",
        [B],
        "x",
        lambda a: a * a if a.sum() > 0 else a.exp(),
        body="x = a\n    if a.sum().item() > 0.0:\n        x = a * a\n    else:\n        x = a.exp()",  # noqa: E501
    ),
    c(
        "list",
        [B, (4,)],
        "xs[2] * xs[1]",
        lambda a, b: (a + b + b) * (a + b),
        body="xs = [a]\n    for i in range(2):\n        xs.append(xs[i] + b)",
    ),
    c(
        "collect",
        [B, (3, 4)],
        "orb.stack(xs, 0).sum(0)",
        lambda a, b: a * b + a * b.exp(),
        body="xs = [a * b]\n    xs.append(a * b.exp())",
    ),
    # edge cases
    c("ones", [(1, 1), (1,)], "(a * b).sum(0) + a.max()", lambda a, b: (a * b).sum(0) + a.max()),
    c("empty", [(0, 4)], "a.exp().sum(0) + a.sum()", lambda a: a.exp().sum(0) + a.sum()),
    c("empty_matmul", [(3, 0), (0, 4)], "a @ b", torch.matmul),
    c("scalar", [()], "a.exp() * a", lambda a: a.exp() * a),
]


def in_f64(f: Callable[..., torch.Tensor]) -> Callable[..., torch.Tensor]:
    """The reference without its own rounding: the gradient of a row with one item is 0, and
    PyTorch's f32 gives 0.00003."""
    return lambda *xs: f(*(x.double() for x in xs)).float()


# LayerNorm of rows with one number. The variance is 0, so the gradient for x (result 1) is exactly
# 0. It is computed as a difference times 1 / sqrt(eps) = 316. If the C compiler joins a
# multiplication and an addition into one instruction (gcc does, clang does not here), the
# difference is the rounding error of numbers around 1. Two such errors: 2 * 2**-24 * 316 = 3.8e-5,
# so 4e-5 is allowed instead of 1e-5. PyTorch's own f32 is off by 3.05e-5. Only this gradient, only
# this shape.
ONE_NUMBER = {1: 4.0}

# The functions of orb.scep and the layers of orb.nn (f32 only).
ORB = [
    c("relu", [(5, 6)], "orb.relu(a)", F.relu),
    c("sigmoid", [(5, 6)], "orb.sigmoid(a)", torch.sigmoid, low=-8.0, high=8.0),
    c("gelu", [(5, 6)], "orb.gelu(a)", F.gelu, low=-4.0, high=4.0),
    c("silu", [(5, 6)], "orb.silu(a)", F.silu),
    c("softmax", [(5, 6)], "orb.softmax(a)", lambda a: F.softmax(a, -1), low=-9.0, high=9.0),
    c("log_softmax", [(2, 3, 6)], "orb.log_softmax(a)", lambda a: F.log_softmax(a, -1)),
    c("gelu_wide", [(40, 70)], "orb.gelu(a)", F.gelu, low=-30.0, high=30.0),
    *[
        c(
            f"attention_{'x'.join(map(str, shape))}_{causal}",
            [shape, shape, shape],
            f"orb.attention(a, b, c, {causal})",
            lambda q, k, v, causal=causal: F.scaled_dot_product_attention(
                q, k, v, is_causal=causal
            ),
        )
        # Four heads and more take the fast path: blocks of 48 rows, strips of 6 rows, 16 columns.
        for shape in [(1, 1, 5, 4), (2, 2, 1, 1), (2, 3, 7, 5), (1, 4, 48, 16), (2, 2, 101, 17)]
        for causal in (True, False)
    ],
    *[
        c(
            f"{name}_{'x'.join(map(str, x))}",
            [x, *rest],
            f"nn.{layer}.forward(a)",
            ref,
            allow=ONE_NUMBER if name == "layer_norm" and x[-1] == 1 else None,
        )
        for name, layer, ref, shapes in [
            (
                "linear",
                "Linear(b, c)",
                lambda a, b, c: F.linear(a, b, c),
                [
                    ((5,), (3, 5), (3,)),
                    ((2, 5), (3, 5), (3,)),
                    ((2, 3, 40), (37, 40), (37,)),
                    ((90, 400), (110, 400), (110,)),
                ],
            ),
            (
                "layer_norm",
                "LayerNorm(b, c)",
                in_f64(lambda a, b, c: F.layer_norm(a, (a.shape[-1],), b, c)),
                [
                    ((6,), (6,), (6,)),
                    ((3, 1), (1,), (1,)),
                    ((2, 3, 17), (17,), (17,)),
                    ((130, 200), (200,), (200,)),
                ],
            ),
        ]
        for x, *rest in shapes
    ],
    c(
        "fused_views",
        [(9, 4, 6), (7, 6), (7,)],
        "nn.LayerNorm(b[0] + 1.0, b[1])"
        ".forward(nn.Linear(b, c).forward(a.transpose(0, 1)).slice(-1, 1, 7))",
        lambda a, b, c: F.layer_norm(
            F.linear(a.transpose(0, 1), b, c)[..., 1:7], (6,), b[0] + 1, b[1]
        ),
    ),
]


def tensor_type(dtype: str, shape: Shape, known: bool) -> str:
    dims = [str(n) if known else "?" for n in shape]
    return f"Tensor[{', '.join([dtype, *dims])}]"


def literal(t: torch.Tensor, dtype: str, device: str) -> str:
    if t.numel() == 0:
        text = "orb.zeros(" + ", ".join(map(str, t.shape)) + ")"
    else:
        items = ", ".join(repr(v) for v in t.flatten().tolist())
        text = f"orb.tensor([{items}]).reshape({', '.join(map(str, t.shape))})"
    if dtype == "f64":
        text += ".to_f64()"
    return text + device


def wave(n: int, low: float, high: float, dtype: torch.dtype) -> torch.Tensor:
    """n numbers that both sides compute exactly (a long list in the program would compile slowly)."""  # noqa: E501
    u = torch.arange(n, dtype=dtype) * 0.4140625
    return low + (high - low) * (u - u.floor())


def spread(t: torch.Tensor, dtype: str, low: float, high: float) -> str:
    """The Scepter code for `wave`."""
    sizes = ", ".join(map(str, t.shape))
    return f"wave{dtype[1:]}(orb.arange({t.numel()}).to_{dtype}() * 0.4140625, {low}, {high - low}).reshape({sizes})"  # noqa: E501


WAVE = """
def wave32(u: Tensor[f32, N], low: f32, width: f32) -> Tensor[f32, N]:
    return low + width * (u - u.floor())

def wave64(u: Tensor[f64, N], low: f64, width: f64) -> Tensor[f64, N]:
    return low + width * (u - u.floor())

"""


def make(case: Case, dtype: str, known: bool, gpu: bool, seed: int):
    """The functions and the calls for one case, and what the program should print."""
    gen = torch.Generator().manual_seed(seed)
    real = torch.float32 if dtype == "f32" else torch.float64
    device = '.to(orb.device("gpu"))' if gpu else ""
    inputs, types = [], []
    for k, shape in enumerate(case.shapes):
        if case.index and k in case.index:
            inputs.append(torch.randint(0, case.below, shape, generator=gen))
            types.append(tensor_type("i64", shape, known))
        elif torch.Size(shape).numel() > 300:
            n = torch.Size(shape).numel()
            inputs.append(wave(n, case.low, case.high, real).reshape(shape))
            types.append(tensor_type(dtype, shape, known))
        else:
            u = torch.rand(shape, generator=gen, dtype=torch.float32)
            inputs.append((case.low + (case.high - case.low) * u).to(real))
            types.append(tensor_type(dtype, shape, known))
    floats = [k for k, t in enumerate(inputs) if t.is_floating_point()]
    for k in floats:
        inputs[k].requires_grad_(True)
    out = case.ref(*inputs)
    if out.numel() > 300:
        weights = wave(out.numel(), 0.5, 1.5, real).reshape(out.shape)
    else:
        weights = (torch.rand(out.shape, generator=gen, dtype=torch.float32) + 0.5).to(real)
    name = f"{case.name}_{dtype}_{'k' if known else 'd'}"
    code = case.code.replace(".TO", f".to_{dtype}()")
    if dtype == "f64" and ".to_f32().to_f64()" in code:
        code = code.replace(".to_f32().to_f64()", ".to_f64()")
    letters = "abc"[: len(inputs)]
    params = ", ".join(f"{x}: {t}" for x, t in zip(letters, types, strict=True))
    weight_type = tensor_type(dtype, tuple(out.shape), known)
    body = f"    {case.body}\n" if case.body else ""
    out_type = tensor_type(dtype, tuple(out.shape), False)
    text = f"def f_{name}({params}) -> {out_type}:\n{body}    return {code}\n\n"
    text += (
        f"def l_{name}({params}, w: {weight_type}) -> Tensor[{dtype}]:\n{body}"
        f"    return (({code}) * w).sum()\n\n"
    )
    args = ", ".join(letters)
    main = [f"def run_{name}():"]
    for x, t in zip(letters, inputs, strict=True):
        d = "i64" if not t.is_floating_point() else dtype
        if t.numel() > 300:
            main.append(f"    {x} = {spread(t, d, case.low, case.high)}{device}")
            continue
        main.append(f"    {x} = {literal(t.detach(), d, device)}")
    if weights.numel() > 300:
        main.append(f"    w = {spread(weights, dtype, 0.5, 1.5)}{device}")
    else:
        main.append(f"    w = {literal(weights, dtype, device)}")
    main.append(f'    print("{name}", f_{name}({args}).flatten().tolist())')
    want = [out.detach().flatten()]
    if case.grad and floats and out.requires_grad:
        (out * weights).sum().backward()
        wrt = ", ".join(map(str, floats))
        main.append(f"    r = value_and_grad(l_{name}, wrt=[{wrt}])({args}, w)")
        for k in floats:
            g = inputs[k].grad
            want.append((torch.zeros_like(inputs[k]) if g is None else g).flatten())
            main.append(f'    print("{name}", r.g{k}.flatten().tolist())')
        smooth = case.steps and "floor" not in case.code and "max" not in case.code
        if dtype == "f64" and smooth and not gpu and out.numel():
            # A step along a random direction, against the gradient.
            for k in floats:
                x = letters[k]
                shape = ", ".join(map(str, case.shapes[k]))
                main.append(f"    v{k} = orb.randn({k + 5}, {shape}).to_f64()".replace(", )", ")"))
                up = ", ".join(f"a{j}" if j == x else j for j in letters).replace(
                    f"a{x}", f"{x} + v{k} * 0.000001"
                )
                down = up.replace(" + v", " - v")
                main.append(f"    d{k} = (l_{name}({up}, w) - l_{name}({down}, w)) / 0.000002")
                main.append(
                    f'    print("{name}", (d{k} - (r.g{k} * v{k}).sum()).flatten().tolist())'
                )
                want.append(torch.zeros(1, dtype=torch.float64))
    text += "\n".join(main) + "\n\n"
    return name, text, f"    run_{name}()", want


def close(got: list[float], want: torch.Tensor, dtype: str, gpu: bool) -> float:
    """The largest error, as a multiple of what is allowed."""
    t = torch.tensor(got, dtype=torch.float64)
    w = want.double()
    if t.shape != w.shape:
        return float("inf")
    if w.numel() == 0:
        return 0.0
    if torch.equal(t.isnan(), w.isnan()):
        keep = ~w.isnan()
        t, w = t[keep], w[keep]
    tolerance = (1e-5 if not gpu else 1e-4) if dtype == "f32" else 1e-6
    scale = 1.0 + w.abs().max().item() if w.numel() else 1.0
    return ((t - w).abs().max().item() / (tolerance * scale)) if w.numel() else 0.0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--no-fuse", action="store_true")
    ap.add_argument("--backend")
    ap.add_argument("--gpu", action="store_true")
    ap.add_argument("--guard", action="store_true", help="stop at accesses outside of a buffer")
    ap.add_argument("--only")
    ap.add_argument("--keep", action="store_true", help="keep the generated programs")
    args = ap.parse_args()
    if args.guard:
        os.environ["SCEPTER_CFLAGS"] = "-DSCT_GUARD"
    todo = []
    for n, case in enumerate(CASES + ORB):
        if args.only and args.only not in case.name:
            continue
        for dtype in ("f32",) if case in ORB or args.gpu else ("f32", "f64"):
            for known in (True, False):
                todo.append((dtype, make(case, dtype, known, args.gpu, 1000 + n)))
    flags = [f for f, on in (("--release", args.release), ("--no-fuse", args.no_fuse)) if on]
    if args.backend:
        flags += ["--backend", args.backend]
    allow = {case.name: case.allow for case in CASES + ORB}
    folder = Path(tempfile.mkdtemp(prefix="orb-ops-"))
    bad = 0
    worst = 0.0
    size = 24  # cases per program
    parts = [todo[k : k + size] for k in range(0, len(todo), size)]

    def execute(k: int):
        text = "import orb\nfrom orb import nn\n" + WAVE + "".join(m[1] for _, m in parts[k])
        text += "def main():\n" + "\n".join(m[2] for _, m in parts[k]) + "\n"
        file = folder / f"ops{k}.scep"
        file.write_text(text, encoding="utf-8")
        run = [str(EXE), "run", *flags, str(file)]
        env = os.environ | {"SCEPTER_GPU_REPORT": "1"}
        return file, subprocess.run(
            run, capture_output=True, text=True, cwd=ROOT, env=env, timeout=900
        )

    with ThreadPoolExecutor(1 if args.gpu else 4) as pool:
        results = list(pool.map(execute, range(len(parts))))
    for part, (file, r) in zip(parts, results, strict=True):
        lines = r.stdout.splitlines()
        if r.returncode != 0:
            bad += 1
            print(f"{file}: exit code {r.returncode}\n{r.stderr[-3000:]}")
            continue
        at = 0
        for dtype, (name, _, _, want) in part:
            allowed = allow.get(name.rsplit("_", 2)[0]) or {}
            for k, w in enumerate(want):
                got_name, _, items = lines[at].partition(" ")
                at += 1
                got = [float(x) for x in items.strip("[]").split(", ") if x]
                error = close(got, w, dtype, args.gpu) if got_name == name else float("inf")
                error /= allowed.get(k, 1.0)
                worst = max(worst, error)
                if not error <= 1:
                    bad += 1
                    what = "result" if k == 0 else f"gradient {k}"
                    print(f"{name}: {what} is off by {error:.3g} times the tolerance")
                    print(f"   got {got[:6]}\n  want {w[:6].tolist()}")
    if args.gpu and not on_gpu([r.stderr for _, r in results], 1700):
        bad += 1
    if not args.keep and bad == 0:
        for f in folder.iterdir():
            f.unlink()
        folder.rmdir()
    label = " ".join(flags + (["--gpu"] if args.gpu else ["--guard"] if args.guard else []))
    print(
        f"orb_vs_torch ops {label}: {len(todo) - min(bad, len(todo))}/{len(todo)} agree (worst error {worst:.2g} of the tolerance)"  # noqa: E501
    )
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
