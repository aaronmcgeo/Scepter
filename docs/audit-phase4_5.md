# Audit of Phase 4.5

Made on 2026-12-24, at the start of Phase 5.

| Exit criterion | Evidence | |
| --- | --- | --- |
| v0.4.0 is released | tag and GitHub release `v0.4.0` | ✅ |
| CI green on Linux and Windows | run 51428332258 on 381455a, 7 of 7 jobs | ✅ |
| `grad` of a `grad` through the fused `LayerNorm` | `tests/orb_vs_torch/ops.py`, up to the third derivative; `tests/native/08_grad_of_grad.scep` | ✅ |
| `matmul2d` against C measured again | bench/history.md: 1.41 on the laptop, 0.47 in Linux CI, with the reason for the difference | ✅ |
| The results say which attention PyTorch used, and have `torch.compile` | bench/RESULTS-phase4_5.md | ✅ `torch.compile` in Linux CI only |
| Every row faster than PyTorch on the CPU | bench/history.md | ✅ with 4 and 6 threads; ❌ with 8 for products of 256 x 256 and 512 x 512 |
| SIMD: whole numbers, `fma`, comparisons, `select` | docs/simd.md | ✅ NEON was not tried on ARM |
| Vulkan back end | docs/gpu.md, CI job `gpu` | ✅ no staging for GPUs with memory of their own |
| `scepter fmt`, language server, extension | docs/lsp.md, docs/editors.md | ✅ |
| Packages of the extension for five systems | run 51428332402, 5 of 5 jobs | ✅ version 0.4.1; not uploaded yet |
| Private files are not in the repository | `git ls-files` finds none | ✅ |

None of the open points blocks Phase 5.

## What the audit found

1. **No new race for the baseline.** The numbers of v0.4.0 are in bench/history.md. Between the tag and the start of this
   phase nothing changed in `compiler/`, `runtime/`, `stdlib/` or `bench/`, so `bench-compare` would have raced a
   program against itself.
2. **CI was red once on `main`**, on 8d8a755, a commit that only changed documentation. A test of the extension's package
   took an error message of the test before it for its own. Fixed in decd06c.
3. **The laptop is nearly full:** 2.8 GB free on C:, 38 GB on D:. Models, tools and builds go to D:.
4. **AddressSanitizer runs only in CI.** The disk of WSL on the laptop is still read-only.
