# Phase 4 report

Goal: tensors with shapes checked at compile time, `grad` in the compiler, the Orb library and fast kernels on
the CPU; release v0.3.0. On 2026-12-22 Aaron moved the Vulkan back end to Phase 4.5 (v0.4.0).

## What was built

- **Shapes** (docs/tensors.md): sizes, names, `?` and `*S` in types; broadcasting, matrix products,
  reductions and reshapes checked at compile time; 65 wrong programs and 47 right ones in
  `compiler/scepter-sema/tests/shapes.rs`.
- **Tensor runtime** (`runtime/tensor/`): counted buffers, views, a pool, and plain reference code for every
  operation.
- **Vizier** (docs/vizier.md): fusion, inlining, buffer reuse, `--vizier-report`.
- **`grad`** (docs/grad.md): from SIR to SIR, through loops, branches, structs and lists.
- **Orb** (docs/orb/): layers, losses, optimizers, data helpers, safetensors.
- **Demos** (`examples/ai/`): two MLPs and a small GPT.
- **Brand** (docs/brand.md).

## Test results

| Test | Result |
| --- | --- |
| Operations against PyTorch, results and gradients (`ops.py`) | 436 of 436 |
| Small GPT, AdamW, SGD, losses against PyTorch (`nn.py`) | 61 of 61 tensors |
| The same without fusion and in release builds (`nn.py`) | 61 of 61 |
| 1,000 training steps | no leaks, peak memory does not grow after step 10 |
| Tensor runtime on Linux under ASan and UBSan, 4 programs | clean |
| Changed thread pool under ThreadSanitizer: 4 `par for` programs and 1,000 training steps | no data races |
| safetensors loader, 600 damaged files under ASan and UBSan | no crash: 581 errors, 19 loaded |

## Speed against PyTorch, 6 threads each

| | Orb | PyTorch |
| --- | --- | --- |
| GPT, 1.8 million parameters: training step | 228 ms | 216 ms |
| the same: inference | 66 ms | 58 ms |
| MLP 784-512-512-10: training step | 4.2 ms | 6.6 ms |
| the same: inference | 0.78 ms | 1.08 ms |
| matrix product 1024 x 1024 | 8.4 ms | 9.4 ms |

## Bugs of earlier phases, fixed here

- A value stored twice, or next to another moved value, at its last use lost a reference and could be freed
  too early: `[a, b, a]`, `P(q.name, q.xs)`. In v0.2.0. One of its snapshots showed the wrong code and had
  been accepted. Tests: `tests/memory/23`, `25`.
- A struct could be freed between reading its last field and taking a reference to that field. Test:
  `tests/memory/24`. The first fix missed one order of instructions; the sanitizers in CI found it after the
  push. Test: `tests/memory/26`.

## Not done

| What | Why |
| --- | --- |
| Vulkan back end (P4-M7) | **moved to Phase 4.5** (v0.4.0) by Aaron's decision; `.to(device)` exists and stays on the CPU with a warning |
| GPT training step in 200 ms | missed: 228 ms with 6 threads (PyTorch 216), 274 ms with 8 (PyTorch 211). Tuning was stopped before the goal. Profile and spread: bench/RESULTS-phase4.md |
| `bf16` tensors | cut (allowed by the plan); files with BF16 can be read |
| Special derivative rules for softmax with cross-entropy, layer norm and attention | the ordinary rules are correct; no measurement shows a need yet |
| CI with the new code | nothing is pushed yet |
