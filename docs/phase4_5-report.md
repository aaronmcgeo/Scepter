# Phase 4.5 report

Goal: beat PyTorch on the CPU, compute on GPUs through Vulkan, and make writing Scepter pleasant: a formatter, a
language server and an extension for VS Code. Release v0.4.0.

## Exit criteria

| Criterion | State |
| --- | --- |
| Gate: v0.3.0 released, CI green, audit (docs/audit-phase4.md) | ✅ |
| SIMD `vec` extended: whole numbers, `fma`, comparisons, `select` | ✅ AVX2 here; NEON is left to clang and was **not tried on ARM** |
| Aliasing proofs, with a loop that vectorizes because of them | ✅ they are from v0.3.0; new are the evidence (docs/simd.md) and a negative test |
| Every row faster than PyTorch on the CPU | ✅ with 4 and 6 threads; ❌ with 8 for the two smallest products (see Speed) |
| Vulkan back end, tested on the Intel GPU and on lavapipe | ✅ with a gap: **no staging for GPUs with memory of their own**, and none to try it on |
| GPU demos | ✅ docs/demos.md |
| `scepter fmt` | ✅ |
| Language server | ✅ |
| Extension for VS Code, packaged and tested | ✅ on Windows and in CI on Linux; the package for Windows x64 contains the language server, other systems have no package yet |
| Other editors | ✅ Neovim tried; Helix only `--health`; **Zed not supported** |
| Benchmarks and history | ✅ bench/RESULTS-phase4_5.md, bench/history.md |
| CI green | ✅ all 7 jobs, among them the new ones `gpu`, `extension` and `pytorch`. The first push had three failures: the rounding of `LayerNorm` with gcc, a command of the extension that waited for its error message to be closed, and a mistake in a test script |
| `python tasks.py check` green locally | ✅ 2026-12-23 |
| Documentation | ✅ |

## What was built

- **Speed on the CPU** (docs/vizier.md, docs/perf/): attention, `LayerNorm`, linear layers with a bias and GELU in one pass
  each; `reshape` without copies; a cache for writing text.
- **GPUs** (docs/gpu.md): kernels as SPIR-V written with `rspirv`; a runtime in C with shared memory, batches and
  fallback; products, lookups and gradients.
- **`scepter fmt`**, **`scepter lsp`** (docs/lsp.md), **`editors/vscode`** (docs/editors.md).
- **`bench-compare`**: races the last release, with a control for the noise.

## Speed

Milliseconds with 6 threads, and the ratio to PyTorch with 4 and 8 (below 1: Scepter is faster):

| | Scepter | PyTorch | Ratio | Against v0.3.0 | 4 threads | 8 threads |
| --- | --- | --- | --- | --- | --- | --- |
| GPT, training step | 156.95 | 242.64 | 0.65 | 0.59 | 0.69 | 0.69 |
| GPT, inference | 48.28 | 76.51 | 0.63 | 0.59 | 0.67 | 0.68 |
| MLP, training step | 3.99 | 7.50 | 0.53 | 0.88 | 0.57 | 0.58 |
| MLP, inference | 0.80 | 1.06 | 0.76 | 0.99 | 0.68 | 0.67 |
| matmul 256 | 0.14 | 0.17 | 0.82 | 1.00 | 0.71 | 1.96 |
| matmul 512 | 0.85 | 1.12 | 0.76 | 1.02 | 0.68 | 1.10 |
| matmul 1024 | 7.69 | 9.15 | 0.84 | 1.02 | 0.65 | 0.91 |

**The goal is met with 4 and 6 threads: every row is faster than PyTorch.** With 8 threads two of the seven rows are
not: products of 256 x 256 and 512 x 512, which take below 1.2 ms and are at the mercy of whatever else runs. PyTorch
used its own fused attention, without `torch.compile` (not possible on this laptop).

Against hand-written C: 1.09 on average, as in v0.3.0 (1.11); the generated code of those programs did not change.
On the integrated GPU a GPT training step takes 197 ms, on the CPU 151 ms (measured together, earlier that day).
All tables: bench/RESULTS-phase4_5.md.

**These numbers hold for the final code.** A race against the state after P45-M2 was planned and is not needed: for all 12
benchmark programs the compiler of M2 and the final one write the same C and the same LLVM IR, apart from the version number. The runtime has one
new function since then (for the second gradient of `LayerNorm`), and none of these programs calls it.

## Tests

| Test | Result |
| --- | --- |
| Compiler, language server and formatter (`cargo test`) | 285 passed |
| Prototype and tools (`pytest`) | 275 passed |
| Programs, on both back ends and in release builds | 174 of 174; one of the release runs leaves out 12 that need a debug build |
| Front end against the prototype | 597 programs, no disagreement |
| Reference counting and loops, random programs | 100 of 100 and 100 of 100 |
| Operations against PyTorch: results and gradients | 476 of 476 in each of 5 modes, one of them with guarded buffers |
| Small GPT, AdamW, SGD against PyTorch | 61 of 61 tensors in each of 5 modes |
| The same on the Intel GPU | 264 of 264 and 61 of 61 |
| GPU: 7 programs, also in small parts, with almost no memory, and without a GPU | all passed; 200 GPT steps stay within 0.0000014 of the CPU, with flat memory and no leaks |
| lavapipe (Linux, no GPU), the same 7 programs | passed with the code of P45-M4, before WSL broke. ASan and UBSan: programs 1 to 4 with the code of M3, 7 with that of M4, 5 and 6 not. In CI all 7 pass on lavapipe with the final code |
| Extension: unit, grammar, and in a real VS Code | 9, all, and 16 of 16; again with the packaged `.vsix` |

**Known issue:** two of the 16 editor tests each failed once, both times inside the full `check`, right after the GPU and
PyTorch tests. "runs, checks and builds the file": VS Code gave no exit code. "fixes a misspelled name": VS Code cancelled
the request. The causes are not known, and the tests are unchanged. On its own the suite then passed 20 times out of 20,
which only rules out a failure rate above about 15%.

## Bugs found on the way

| Bug | Since | Found by |
| --- | --- | --- |
| `orb.arange(n) + at` crashed the compiler | v0.3.0 | writing the text generator |
| `orb.set_parameters` moved a model back to the CPU, so P45-M3's "GPT on the GPU" test ran on the CPU | this phase | reading `--gpu-report` |
| No barrier between two batches on the GPU | this phase | reading the specification; no test can show it here |
| A write into a tensor that the GPU still had to read | this phase | tests/gpu/03 |
| `grad` of a `grad` through `LayerNorm` was lost with the fused version | this phase | Aaron; restored, with a test up to the third derivative |
| The third derivative of PyTorch's own `layer_norm` (2.16) is wrong | PyTorch | the same test; finite differences confirm ours |

## What went wrong in the work itself

- Three benchmarks once ran at the same time and led to two wrong claims about threads. They were taken back, and the
  tools now hold a lock and refuse to run on battery.
- Tests on Linux filled the last space on C: with crash dumps, and the disk of WSL went read-only. No Linux test ran
  after that. What was open then (tests/gpu/05 and 06 under ASan and UBSan) is still open; instead, `-DSCT_GUARD` ends
  every buffer at a forbidden page and is part of `check`.
- Vulkan's validation layer was silent about missing barriers, but also when *all* barriers were taken out. So its
  silence says nothing.

## Not done

| What | Why |
| --- | --- |
| Fused attention, `LayerNorm` and linear layers on the GPU | the gap to PyTorch was on the CPU; the composed versions run there. docs/gpu.md says so |
| GELU and the bias inside the product before them on the CPU | the goal was reached without it |
| Staging buffers for GPUs with memory of their own | no such GPU to test on |
| Reductions with subgroups on the GPU | in the cut list |
| Rewriting kernels with Scepter's own `vec` | they are C, next to the matrix product they use |
| Threads pinned to the fast cores | measured: waiting for slow cores costs at most 9% |
| `torch.compile` on the laptop | on Windows it needs Microsoft's compiler, which needs an administrator and room on C:. The CI job `pytorch` measures it on Linux: Scepter needs 0.67 to 0.69 of its time for a training step of the GPT and 0.75 for inference |
| A debugger configuration in VS Code | first in the cut list; docs/editors.md describes the manual way |
| Packages of the extension for Linux and macOS | need a build of the language server on each system. For Windows x64 Aaron has [published](https://marketplace.visualstudio.com/items?itemName=aaronmcgeo.scepter-lang) it |
| `grad` of a `grad` through products and attention | as in v0.3.0 |

## For Phase 5

- The products run at about 100 billion multiply-adds a second inside the GPT and at 135 to 170 on their own. That is the
  largest speed-up left on the CPU.
- Inference with 8-bit weights will need its own small kernels. `docs/perf/gpt-profile-after.md` shows where the time goes.
- The GPU is worth another look on a machine with a larger one. There, fused attention and staging come first.
