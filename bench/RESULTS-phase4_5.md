# Phase 4.5 benchmarks (v0.4.0)

Measured on 2026-12-23. The set of the release in [history.md](history.md) has the same numbers.

i3-1215U (2 fast and 4 slow cores, 8 GB), Windows 11, on mains power. `python tasks.py bench-compare`: v0.3.0 built
from its tag, the working tree, v0.3.0 once more and PyTorch 2.16.0+cpu (or hand-written C) in random order. Medians,
with the fastest and slowest tenth. Below 1 in "Ratio": Scepter is faster. "Against v0.3.0": below 1 is faster than
before; "against itself" shows how much of that can be noise. 60 timings a row, up to 180 where the noise was above 5%.

- **PyTorch's attention is its own fused one**, `F.scaled_dot_product_attention(..., is_causal=True)`, not one written
  out by hand. It runs in its normal mode (eager), with the same number of threads.
- **¹ `torch.compile`** needs Microsoft's C++ compiler on Windows, and this laptop does not have it (clang-cl and g++ were
  tried). So the laptop's numbers say nothing about PyTorch with `torch.compile`. Linux CI has measured it: see below.
- **6 threads was measured twice.** During the first time somebody used the laptop: PyTorch's own times were up to three
  times as long. What stands here is all of the second time.
- **`matmul_256` with 8 threads** failed the 5% rule (1.93 against v0.3.0). It takes about 0.12 or about 0.32 ms, with
  both versions, depending on whether something else needs a core. 80 more runs of each, taking turns: 1.03. With all 8
  threads in use, the small products are not reliably faster than PyTorch's.

## Against PyTorch and v0.3.0 (CPU)

4 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.3.0 | v0.3.0 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.14 (0.12 to 0.22) | 0.20 (0.19 to 0.21) | 0.71 | 0.98 | 0.99 | 180 | - | - |
| matmul_512 | 1.07 (0.94 to 1.54) | 1.58 (1.56 to 1.66) | 0.68 | 0.97 | 0.90 | 180 | - | - |
| matmul_1024 | 8.53 (8.10 to 10.83) | 13.14 (12.78 to 13.50) | 0.65 | 0.97 | 1.00 | 180 | - | - |
| mlp_train | 4.02 (3.40 to 5.19) | 7.08 (6.03 to 8.35) | 0.57 | 0.90 | 1.02 | 180 | - | - |
| mlp_infer | 0.85 (0.71 to 1.10) | 1.26 (1.15 to 1.45) | 0.68 | 0.91 | 0.91 | 180 | - | - |
| gpt_train | 196.01 (146.63 to 305.80) | 284.16 (243.25 to 1069.91) | 0.69 | 0.63 | 0.99 | 180 | not possible here ¹ | - |
| gpt_infer | 60.09 (43.83 to 94.10) | 90.01 (73.18 to 372.58) | 0.67 | 0.58 | 0.94 | 180 | not possible here ¹ | - |

6 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.3.0 | v0.3.0 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.14 (0.12 to 0.37) | 0.17 (0.14 to 0.20) | 0.82 | 1.00 | 1.02 | 120 | - | - |
| matmul_512 | 0.85 (0.82 to 1.37) | 1.12 (1.08 to 1.35) | 0.76 | 1.02 | 0.99 | 120 | - | - |
| matmul_1024 | 7.69 (7.31 to 8.52) | 9.15 (8.83 to 9.83) | 0.84 | 1.02 | 1.00 | 120 | - | - |
| mlp_train | 3.99 (3.56 to 6.44) | 7.50 (6.03 to 9.19) | 0.53 | 0.88 | 0.98 | 180 | - | - |
| mlp_infer | 0.80 (0.73 to 2.06) | 1.06 (0.97 to 1.76) | 0.76 | 0.99 | 0.98 | 180 | - | - |
| gpt_train | 156.95 (141.82 to 236.26) | 242.64 (206.35 to 373.54) | 0.65 | 0.59 | 1.01 | 180 | not possible here ¹ | - |
| gpt_infer | 48.28 (40.36 to 91.44) | 76.51 (62.87 to 116.55) | 0.63 | 0.59 | 0.98 | 180 | not possible here ¹ | - |

8 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.3.0 | v0.3.0 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.33 (0.11 to 0.57) | 0.17 (0.14 to 0.25) | 1.96 | 1.93 **slower** | 1.04 | 120 | - | - |
| matmul_512 | 1.14 (0.73 to 1.62) | 1.04 (0.89 to 1.24) | 1.10 | 1.00 | 1.00 | 120 | - | - |
| matmul_1024 | 7.16 (6.33 to 9.08) | 7.86 (6.84 to 10.69) | 0.91 | 1.02 | 1.01 | 120 | - | - |
| mlp_train | 4.04 (3.18 to 10.56) | 7.00 (6.24 to 9.02) | 0.58 | 0.99 | 1.02 | 180 | - | - |
| mlp_infer | 0.66 (0.64 to 2.60) | 0.98 (0.88 to 1.34) | 0.67 | 0.98 | 1.00 | 180 | - | - |
| gpt_train | 149.79 (138.53 to 203.64) | 216.03 (201.19 to 241.96) | 0.69 | 0.61 | 1.03 | 60 | not possible here ¹ | - |
| gpt_infer | 44.39 (39.17 to 53.55) | 65.49 (59.29 to 72.93) | 0.68 | 0.61 | 1.01 | 60 | not possible here ¹ | - |

## `torch.compile` (Linux CI, not the laptop)

CI job `pytorch`, run 51379886604 of 2026-12-23 at da80666: a GitHub runner with 4 logical cores, 4 threads, PyTorch
2.16.0+cpu, 3 rounds of 10 timings each. A shared server: a first impression, not to be mixed with the numbers of
the laptop. PyTorch's attention is `F.scaled_dot_product_attention(..., is_causal=True)` in both columns.

| | Scepter, ms | PyTorch, ms | Ratio | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.14 (0.13 to 0.15) | 0.18 (0.17 to 0.18) | 0.78 | - | - |
| matmul_512 | 1.04 (1.04 to 1.08) | 1.38 (1.34 to 1.39) | 0.76 | - | - |
| matmul_1024 | 8.60 (8.29 to 8.74) | 10.83 (10.54 to 10.88) | 0.79 | - | - |
| mlp_train | 2.02 (1.98 to 2.05) | 4.12 (3.81 to 4.17) | 0.49 | - | - |
| mlp_infer | 0.80 (0.77 to 0.81) | 0.97 (0.96 to 0.98) | 0.82 | - | - |
| gpt_train | 111.46 (110.03 to 113.77) | 172.74 (167.99 to 190.68) | 0.65 | 162.31 (154.41 to 176.52) | 0.69 |
| gpt_infer | 35.24 (34.88 to 35.84) | 46.46 (45.85 to 49.29) | 0.76 | 46.79 (45.59 to 47.53) | 0.75 |

A second run on the same day (51388306424 at ae76f3c) got a slower machine; the ratios stayed about the same:

| | Scepter, ms | PyTorch, ms | Ratio | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.20 (0.20 to 0.22) | 0.26 (0.25 to 0.27) | 0.80 | - | - |
| matmul_512 | 1.52 (1.50 to 1.54) | 1.94 (1.92 to 2.02) | 0.78 | - | - |
| matmul_1024 | 11.73 (11.68 to 11.81) | 15.07 (14.98 to 15.79) | 0.78 | - | - |
| mlp_train | 3.32 (3.24 to 3.40) | 6.25 (6.18 to 6.33) | 0.53 | - | - |
| mlp_infer | 1.17 (1.15 to 1.18) | 1.50 (1.49 to 1.53) | 0.78 | - | - |
| gpt_train | 165.05 (164.02 to 168.26) | 244.31 (241.23 to 256.37) | 0.68 | 244.62 (235.12 to 256.51) | 0.67 |
| gpt_infer | 53.32 (53.15 to 54.52) | 69.77 (69.32 to 73.03) | 0.76 | 70.69 (70.30 to 75.86) | 0.75 |

## Against C

Whole programs, 20 timings each. Above 1: slower than C.

|  | Scepter, ms | C, ms | Ratio | Against v0.3.0 | v0.3.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| nbody | 60.13 (57.43 to 65.51) | 49.20 (46.45 to 52.75) | 1.22 | 1.02 | 1.01 | 20 |
| spectral_norm | 54.17 (50.46 to 58.83) | 48.86 (47.04 to 51.80) | 1.11 | 1.02 | 1.02 | 20 |
| binary_trees | 252.42 (222.94 to 286.91) | 530.15 (513.77 to 595.23) | 0.48 | 1.05 | 1.00 | 20 |
| fannkuch | 225.12 (213.05 to 237.96) | 185.16 (182.35 to 192.82) | 1.22 | 1.01 | 1.00 | 20 |
| mandelbrot | 95.70 (91.77 to 99.78) | 89.63 (85.10 to 96.22) | 1.07 | 1.00 | 1.01 | 20 |
| word_freq | 52.79 (50.67 to 56.18) | 30.74 (28.61 to 32.77) | 1.72 | 0.99 | 1.00 | 20 |
| fib | 30.49 (28.26 to 36.28) | 30.00 (28.30 to 33.67) | 1.02 | 1.03 | 1.02 | 20 |
| matmul | 107.99 (104.68 to 121.56) | 101.05 (96.14 to 110.71) | 1.07 | 1.01 | 1.03 | 20 |
| matmul2d | 145.14 (139.84 to 158.87) | 104.87 (98.22 to 123.00) | 1.38 | 1.02 | 0.98 | 20 |
| **geometric mean** | | | **1.09** | | | |

**`matmul2d`** depends on the machine more than on Scepter. The C version uses a two-dimensional array, Scepter a list of
lists. Measured again on the quiet laptop, 60 runs each: 1.41, and 1.12 for C with the same layout as Scepter. In Linux CI
(AMD EPYC, two runs of the same commit): 0.47 and 0.47, but there the C array is the slow one; against C with the same
layout and the same checks Scepter takes the same time (181 ms and 181 ms). The 2.04 of an earlier run was noise. The code
generated for all nine programs is the same as in v0.3.0.

## CPU (6 threads) against the integrated GPU

The same programs, 60 timings each, taking turns (measured after P45-M2, earlier the same day). Everything ran on the GPU, nothing was copied.

| | CPU, ms | GPU, ms | GPU / CPU |
| --- | --- | --- | --- |
| matmul_256 | 0.17 (0.13 to 0.32) | 0.57 (0.45 to 0.79) | 3.34 |
| matmul_512 | 0.91 (0.82 to 2.36) | 2.19 (1.77 to 2.47) | 2.40 |
| matmul_1024 | 8.89 (7.22 to 24.36) | 8.32 (8.03 to 10.12) | 0.94 |
| mlp_train | 4.10 (3.72 to 5.54) | 4.80 (3.83 to 7.03) | 1.17 |
| mlp_infer | 0.77 (0.73 to 0.96) | 1.50 (1.27 to 1.70) | 1.95 |
| gpt_train | 150.89 (144.74 to 157.50) | 196.68 (187.17 to 210.41) | 1.30 |
| gpt_infer | 44.31 (39.27 to 67.70) | 70.44 (67.21 to 73.71) | 1.59 |

## Writing text with tiny_gpt

Before and after the attention cache, 6 runs each:

- writing 1000 characters, old: 3734 ms (3196 to 4064), 268 characters a second
- writing 1000 characters, new: 1304 ms (1092 to 1884), 767 characters a second

The fused kernels for transformers are CPU-only for now, so this is not what the GPU could do: [gpu.md](../docs/gpu.md).

## `par for`

Mandelbrot (bench/par/mandel_par.scep), best of 5 runs.

| back end | threads | time (s) | speedup | output |
|---|---|---|---|---|
| c | 1 | 0.291 | 1.00x | 80512061 |
| c | 2 | 0.153 | 1.90x | 80512061 |
| c | 4 | 0.079 | 3.69x | 80512061 |
| c | all (8) | 0.050 | 5.87x | 80512061 |
| llvm | 1 | 0.257 | 1.00x | 80512061 |
| llvm | 2 | 0.160 | 1.61x | 80512061 |
| llvm | 4 | 0.081 | 3.18x | 80512061 |
| llvm | all (8) | 0.049 | 5.28x | 80512061 |
