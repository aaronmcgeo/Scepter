# Audit of Phase 4

Made on 2026-12-22, at the start of Phase 4.5.

| Exit criterion | Evidence | |
| --- | --- | --- |
| Audit of Phases 1 to 3 | docs/audit-phases-1-3.md | ✅ |
| Repository moved up one folder | docs/decisions.md | ✅ |
| Shapes checked at compile time, at least 40 error tests | `compiler/scepter-sema/tests/shapes.rs`: 65 wrong programs | ✅ |
| Tensor runtime: views, in-place, f32, f64, i32, i64, step pool | `runtime/tensor/`, `tests/native/04`, `07` | ✅ |
| `bf16` tensors | files with BF16 can be read; there is no BF16 tensor | ❌ cut, as the plan allowed |
| Fusion, blocked matrix product, threads, `--vizier-report` | docs/vizier.md | ✅ |
| Kernel chosen by CPU at run time | release builds use the CPU they are compiled on | ❌ not done |
| `grad` in the compiler, finite differences and PyTorch | `tasks.py orb-test`: 436 of 436 | ✅ |
| Orb: layers, optimizers, data, safetensors | `orb_vs_torch/nn.py`: 61 of 61; docs/orb/parity.md | ✅ |
| Vulkan back end | docs/gpu.md | moved to Phase 4.5 |
| Demos: MLP, MNIST, tiny GPT | docs/demos.md | ✅ on the CPU |
| Benchmarks against PyTorch, published | bench/RESULTS-phase4.md | ✅ published; the GPT step misses 200 ms |
| Branding | docs/brand.md, assets/brand/ | ✅ |
| `check` green locally | 2026-12-22, 170 programs | ✅ |
| CI green on Linux and Windows | run 51079671798 on a3be232, and again on 2026-12-23 | ✅ |
| Documentation | docs/, CHANGELOG 0.3.0, devlog 005 draft | ✅ |

## What the audit found

1. **CI was red on the first push of Phase 4.** `check` had only run on one Windows laptop. Four problems, one
   of them a value freed too early. All fixed; the memory bug has a test (`tests/memory/26`).
2. **Two items were missing from the "Not done" list** of the Phase 4 report: a kernel chosen at run time by
   the CPU, and measurements with 4 threads in the final run.
3. **SIMD `vec` and aliasing proofs**, which this phase lists as open, exist since v0.3.0 (DQ-33, DQ-37). Open are
   integer vectors, fused multiply-add, comparisons, `select` and more reductions.
