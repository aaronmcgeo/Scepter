# Benchmark history

One set of rows per release. New sets go on top; old rows are never changed. A ratio above 1 means Scepter is
slower. Times are medians, with the fastest and slowest tenth in brackets.

## v0.4.0 (2026-12-23)

i3-1215U (2 fast and 4 slow cores, 8 GB), Windows 11, on mains power. `python tasks.py bench-compare`: v0.3.0 built
from its tag, the working tree, v0.3.0 once more and PyTorch 2.16.0+cpu (or hand-written C) in random order. Medians,
with the fastest and slowest tenth. Below 1 in "Ratio": Scepter is faster. "Against v0.3.0": below 1 is faster than
before; "against itself" shows how much of that can be noise. 60 timings a row, up to 180 where the noise was above 5%.

- **PyTorch's attention is its own fused one**, `F.scaled_dot_product_attention(..., is_causal=True)`, not one written
  out by hand. It runs in its normal mode (eager), with the same number of threads.
- **¹ `torch.compile`** needs Microsoft's C++ compiler on Windows, and this laptop does not have it (clang-cl and g++ were
  tried). So the numbers here say nothing about PyTorch with `torch.compile`. The CI job `pytorch` measures it on Linux,
  from the first push of this phase on.
- **6 threads was measured twice.** During the first time somebody used the laptop: PyTorch's own times were up to three
  times as long. What stands here is all of the second time.
- **`matmul_256` with 8 threads** failed the 5% rule (1.93 against v0.3.0). It takes about 0.12 or about 0.32 ms, with
  both versions, depending on whether something else needs a core. 80 more runs of each, taking turns: 1.03. With all 8
  threads in use, the small products are not reliably faster than PyTorch's.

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

Against C. Whole programs, 20 timings each. Above 1: slower than C.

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

## v0.3.0 (2026-12-22, commit 977f78a)

i3-1215U, Windows 11, PyTorch 2.16.0+cpu. 60 timings each, taking turns. Details: RESULTS-phase4.md.

6 threads:

| Benchmark | Scepter, ms | PyTorch, ms | Ratio |
| --- | --- | --- | --- |
| matmul_256 | 0.12 (0.12 to 0.14) | 0.15 (0.14 to 0.19) | 0.82 |
| matmul_512 | 0.87 (0.80 to 1.15) | 1.15 (1.09 to 1.69) | 0.76 |
| matmul_1024 | 8.36 (7.65 to 10.08) | 9.41 (8.91 to 12.37) | 0.89 |
| mlp_train | 4.22 (3.97 to 4.63) | 6.64 (5.48 to 8.99) | 0.64 |
| mlp_infer | 0.78 (0.74 to 1.02) | 1.08 (0.99 to 1.46) | 0.72 |
| gpt_train | 227.80 (215.08 to 257.12) | 216.37 (193.66 to 249.69) | 1.05 |
| gpt_infer | 66.31 (63.53 to 75.92) | 58.44 (55.88 to 76.25) | 1.13 |

8 threads:

| Benchmark | Scepter, ms | PyTorch, ms | Ratio |
| --- | --- | --- | --- |
| matmul_256 | 0.12 (0.11 to 0.35) | 0.14 (0.12 to 0.25) | 0.87 |
| matmul_512 | 0.74 (0.73 to 0.87) | 0.93 (0.85 to 1.21) | 0.79 |
| matmul_1024 | 7.46 (6.12 to 9.22) | 7.96 (7.11 to 10.70) | 0.94 |
| mlp_train | 5.17 (3.35 to 8.88) | 7.34 (6.31 to 8.61) | 0.70 |
| mlp_infer | 0.96 (0.65 to 2.76) | 1.13 (0.94 to 1.46) | 0.85 |
| gpt_train | 273.97 (233.48 to 333.55) | 211.20 (193.51 to 267.43) | 1.30 |
| gpt_infer | 75.37 (65.94 to 92.40) | 59.88 (47.32 to 73.04) | 1.26 |

4 threads were not measured in this run. Against C: geometric mean 1.11 with the LLVM back end and 1.09 with the
C back end (RESULTS.md, measured at e512a3e and not again since).
