# Benchmark history

One set of rows per release. New sets go on top; old rows are never changed. A ratio above 1 means Scepter is
slower. Times are medians, with the fastest and slowest tenth in brackets.

## v0.6.1 (measured 2026-12-31, after the release)

i3-1215U (2 fast and 4 slow cores, 8 GB), Windows 11, on mains power. `python tasks.py bench-compare`: v0.6.1 built from its tag, the working tree of the day after, v0.6.1 once more and PyTorch 2.16.0+cpu (or hand-written C) in random order.
Medians, with the fastest and slowest tenth. This is the base that v0.7.0 is measured against.

**`bench-compare` failed for one of 30 rows**, `matmul_256` with 6 threads (1.07). It is noise: except for `fannkuch`, which is raced against v0.5.0, both programs of every row were the same, byte for byte without the time of the build. So "Against v0.6.1" shows here what this race cannot
tell apart: 0.95 to 1.07. The row was not raced again. Since then the tool says "same program" in such a row ([docs/perf/phase6_5.md](../docs/perf/phase6_5.md)).

Against PyTorch: 4 rounds of 15 timings or more, shuffled. Its attention is `F.scaled_dot_product_attention(..., is_causal=True)`. `torch.compile` does not work on this machine.

4 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.6.1 | v0.6.1 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.13 (0.12 to 0.18) | 0.20 (0.20 to 0.21) | 0.64 | 0.99 | 1.07 | 180 | - | - |
| matmul_512 | 0.96 (0.86 to 1.01) | 1.56 (1.54 to 1.58) | 0.62 | 0.99 | 0.98 | 180 | - | - |
| matmul_1024 | 7.41 (7.30 to 7.64) | 12.89 (12.73 to 13.18) | 0.57 | 1.00 | 1.00 | 180 | - | - |
| mlp_train | 3.31 (3.11 to 3.54) | 5.47 (5.21 to 6.21) | 0.61 | 0.98 | 1.00 | 120 | - | - |
| mlp_infer | 0.72 (0.66 to 0.76) | 1.21 (1.14 to 1.23) | 0.59 | 0.96 | 0.97 | 120 | - | - |
| gpt_train | 126.15 (124.74 to 132.44) | 222.69 (216.90 to 230.33) | 0.57 | 1.00 | 1.00 | 60 | - | - |
| gpt_infer | 36.74 (35.52 to 38.01) | 70.92 (69.78 to 72.34) | 0.52 | 1.00 | 1.00 | 60 | - | - |

6 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.6.1 | v0.6.1 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.11 (0.11 to 0.14) | 0.15 (0.14 to 0.16) | 0.78 | 1.07 **slower** | 1.01 | 60 | - | - |
| matmul_512 | 0.73 (0.73 to 0.74) | 1.06 (1.06 to 1.10) | 0.69 | 1.00 | 1.03 | 60 | - | - |
| matmul_1024 | 6.18 (6.08 to 6.44) | 8.80 (8.64 to 8.96) | 0.70 | 1.00 | 0.99 | 60 | - | - |
| mlp_train | 3.07 (2.97 to 3.26) | 5.28 (4.63 to 5.49) | 0.58 | 0.99 | 1.01 | 60 | - | - |
| mlp_infer | 0.64 (0.62 to 0.65) | 0.95 (0.94 to 1.01) | 0.67 | 0.98 | 1.01 | 60 | - | - |
| gpt_train | 107.85 (106.48 to 110.81) | 175.26 (171.34 to 181.07) | 0.62 | 1.00 | 1.00 | 60 | - | - |
| gpt_infer | 29.87 (29.46 to 30.68) | 54.52 (53.49 to 55.76) | 0.55 | 1.00 | 1.00 | 60 | - | - |

8 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.6.1 | v0.6.1 against itself | Timings | torch.compile, ms | Ratio |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.11 (0.11 to 0.13) | 0.13 (0.12 to 0.14) | 0.88 | 1.01 | 1.01 | 60 | - | - |
| matmul_512 | 0.73 (0.73 to 0.79) | 0.84 (0.83 to 0.89) | 0.87 | 1.00 | 1.00 | 60 | - | - |
| matmul_1024 | 5.64 (5.58 to 6.12) | 6.75 (6.71 to 6.82) | 0.83 | 1.00 | 1.00 | 60 | - | - |
| mlp_train | 2.94 (2.88 to 3.11) | 4.92 (4.42 to 5.88) | 0.60 | 0.95 | 0.99 | 60 | - | - |
| mlp_infer | 0.59 (0.58 to 0.60) | 0.78 (0.74 to 0.84) | 0.75 | 0.95 | 1.01 | 60 | - | - |
| gpt_train | 101.71 (101.06 to 103.71) | 175.84 (146.88 to 188.78) | 0.58 | 1.00 | 1.00 | 60 | - | - |
| gpt_infer | 27.31 (27.11 to 27.88) | 45.69 (44.31 to 46.40) | 0.60 | 0.99 | 1.00 | 60 | - | - |

Against C (at least 20 timings each, whole programs, in random order):

|  | Scepter, ms | C, ms | Ratio | Against v0.6.1 | v0.6.1 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| nbody | 53.36 (52.29 to 56.54) | 43.24 (42.91 to 46.24) | 1.23 | 0.99 | 0.99 | 20 |
| spectral_norm | 48.43 (46.02 to 49.91) | 43.55 (42.61 to 46.33) | 1.11 | 1.01 | 1.00 | 20 |
| binary_trees | 199.13 (192.39 to 213.15) | 469.80 (462.93 to 476.59) | 0.42 | 1.01 | 1.00 | 20 |
| fannkuch (against v0.5.0) | 201.44 (199.13 to 209.89) | 170.32 (167.84 to 175.32) | 1.18 | 1.03 | 1.01 | 20 |
| mandelbrot | 85.66 (85.03 to 87.90) | 80.66 (79.99 to 85.94) | 1.06 | 0.98 | 1.00 | 20 |
| word_freq | 44.08 (42.24 to 46.52) | 25.34 (24.91 to 27.07) | 1.74 | 1.02 | 1.01 | 20 |
| fib | 29.14 (28.34 to 30.10) | 25.41 (24.84 to 26.85) | 1.15 | 1.00 | 1.00 | 20 |
| matmul | 95.37 (93.68 to 135.52) | 91.77 (89.30 to 102.69) | 1.04 | 1.00 | 1.01 | 20 |
| matmul2d | 125.00 (118.81 to 144.77) | 92.64 (90.90 to 110.69) | 1.35 | 0.99 | 0.97 | 20 |
| **geometric mean** | | | **1.08** | | | |

## v0.6.0 (measured 2026-12-29, before the release)

i3-1215U (2 fast and 4 slow cores, 8 GB), Windows 11, on mains power. `python tasks.py bench-compare`: v0.5.0 built from its tag, the working tree, v0.5.0 once more and PyTorch
2.16.0+cpu (or hand-written C) in random order. Medians, with the fastest and slowest tenth. Below 1 in "Ratio": Scepter is faster. "Against v0.5.0": below 1 is faster than before. More tables, and where Scepter
loses, are in [RESULTS-phase6.md](RESULTS-phase6.md).

**`bench-compare` failed for three of 30 rows**, which were more than 5% slower than v0.5.0, and by more than v0.5.0 differs from itself. Raced again, `mlp_infer` with 6 threads was 0.96 and `matmul2d` 1.00. `fannkuch` stayed slower, 1.09 (1.07 to 1.11): the same code at a worse place in memory.
The 21 rows with tensors are 1.07 times as fast as v0.5.0 (geometric mean of old time / new time; v0.5.0 against itself 0.99).

4 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.5.0 | v0.5.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.17 (0.14 to 0.31) | 0.24 (0.21 to 0.37) | 0.74 | 0.96 | 0.94 | 180 |
| matmul_512 | 1.33 (0.94 to 1.57) | 1.81 (1.74 to 1.92) | 0.74 | 0.88 | 0.97 | 180 |
| matmul_1024 | 10.82 (9.98 to 15.29) | 14.74 (14.39 to 15.34) | 0.73 | 0.93 | 0.99 | 180 |
| mlp_train | 4.87 (4.17 to 5.63) | 7.66 (6.99 to 8.80) | 0.64 | 0.99 | 1.03 | 180 |
| mlp_infer | 1.02 (0.92 to 1.38) | 1.44 (1.35 to 1.55) | 0.71 | 0.88 | 1.04 | 180 |
| gpt_train | 188.34 (173.86 to 206.86) | 283.03 (274.40 to 298.10) | 0.67 | 0.89 | 0.99 | 60 |
| gpt_infer | 56.95 (50.09 to 66.43) | 84.45 (81.61 to 89.18) | 0.67 | 0.88 | 1.00 | 60 |

6 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.5.0 | v0.5.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.13 (0.11 to 0.22) | 0.17 (0.15 to 0.29) | 0.74 | 0.93 | 0.96 | 180 |
| matmul_512 | 0.89 (0.79 to 1.05) | 1.22 (1.09 to 1.25) | 0.73 | 1.00 | 1.09 | 180 |
| matmul_1024 | 8.23 (6.75 to 9.10) | 9.93 (9.06 to 10.26) | 0.83 | 0.97 | 0.96 | 180 |
| mlp_train | 4.23 (3.65 to 7.55) | 6.35 (5.90 to 7.27) | 0.67 | 1.09 | 1.04 | 60 |
| mlp_infer | 0.79 (0.69 to 1.73) | 1.12 (1.07 to 1.14) | 0.71 | 1.05 **slower** | 0.96 | 60 |
| gpt_train | 130.27 (111.73 to 157.60) | 212.95 (183.79 to 287.60) | 0.61 | 0.92 | 1.01 | 180 |
| gpt_infer | 37.43 (31.11 to 50.95) | 69.53 (58.02 to 114.81) | 0.54 | 0.88 | 1.11 | 180 |

8 threads:

|  | Scepter, ms | PyTorch, ms | Ratio | Against v0.5.0 | v0.5.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.14 (0.11 to 0.19) | 0.14 (0.11 to 0.22) | 1.00 | 0.89 | 1.06 | 180 |
| matmul_512 | 0.77 (0.73 to 1.06) | 0.93 (0.85 to 1.11) | 0.83 | 0.96 | 1.00 | 180 |
| matmul_1024 | 6.41 (6.11 to 8.32) | 7.50 (6.80 to 9.45) | 0.85 | 0.90 | 1.00 | 180 |
| mlp_train | 3.55 (3.15 to 5.13) | 5.93 (5.14 to 7.38) | 0.60 | 0.90 | 1.03 | 60 |
| mlp_infer | 0.79 (0.64 to 1.15) | 0.89 (0.86 to 1.17) | 0.89 | 1.01 | 0.96 | 60 |
| gpt_train | 127.72 (107.47 to 218.57) | 224.29 (170.32 to 301.22) | 0.57 | 0.93 | 1.01 | 180 |
| gpt_infer | 40.13 (28.52 to 68.02) | 71.22 (62.63 to 105.41) | 0.56 | 0.82 | 1.02 | 180 |

Against C (at least 20 timings each, whole programs, in random order):

|  | Scepter, ms | C, ms | Ratio | Against v0.5.0 | v0.5.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| nbody | 55.97 (54.41 to 59.17) | 46.56 (44.71 to 48.99) | 1.20 | 1.01 | 1.01 | 20 |
| spectral_norm | 50.15 (47.73 to 57.67) | 46.80 (44.81 to 48.79) | 1.07 | 1.01 | 0.99 | 20 |
| binary_trees | 227.52 (215.11 to 270.95) | 497.86 (487.17 to 509.84) | 0.46 | 1.01 | 1.00 | 20 |
| fannkuch | 217.85 (212.09 to 226.94) | 179.60 (174.23 to 186.62) | 1.21 | 1.05 **slower** | 1.00 | 20 |
| mandelbrot | 93.39 (89.11 to 95.96) | 86.71 (84.72 to 90.06) | 1.08 | 1.01 | 0.98 | 20 |
| word_freq | 46.70 (45.03 to 49.84) | 27.26 (25.89 to 29.33) | 1.71 | 1.00 | 1.01 | 20 |
| fib | 30.88 (29.40 to 32.15) | 26.64 (25.72 to 28.70) | 1.16 | 1.01 | 0.98 | 20 |
| matmul | 102.32 (97.04 to 111.09) | 98.75 (93.92 to 104.65) | 1.04 | 1.02 | 1.00 | 20 |
| matmul2d | 145.52 (140.93 to 152.98) | 100.07 (96.85 to 108.20) | 1.45 | 1.10 **slower** | 1.01 | 20 |
| **geometric mean** | | | **1.10** | | | |

Language models, 4 threads, a prompt of 38 tokens, tokens per second, against the better build of llama.cpp b13683. 42 timed runs each:

| Model | Format | Writing: Scepter | llama.cpp | | Reading: Scepter | llama.cpp | | Memory, MB: Scepter | llama.cpp |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Q4_K_M | 166 | 166 | +0% | 1725 | 460 | 3.8x | 132 | 151 |
| SmolLM2-135M | Q8_0 | 133 | 136 | -2% | 1744 | 538 | 3.2x | 171 | 181 |
| SmolLM2-135M | Q4_0 | 193 | 202 | -4% | 1799 | 1196 | +50% | 118 | 192 |
| SmolLM2-135M | bf16 | 75.3 | 75.2 | +0% | 878 | 702 | +25% | 294 | 307 |
| Qwen2.5-0.5B | Q4_K_M | 45.2 | 44.8 | +1% | 515 | 149 | 3.5x | 444 | 493 |
| Qwen2.5-0.5B | Q8_0 | 37.5 | 39.2 | -4% | 470 | 171 | 2.7x | 578 | 596 |
| Qwen2.5-0.5B | bf16 | 21.1 | 21.1 | +0% | 240 | 223 | +8% | 1032 | 1057 |
| Llama-3.2-1B | Q4_K_M | 25.3 | 23.4 | +8% | 215 | 199 | +8% | 864 | 1359 |
| Granite-3.1-1B-A400M | Q4_K_M | 68.9 | 63.2 | +9% | 406 | 189 | 2.1x | 860 | 1470 |
| Llama-3.2-3B | Q4_K_M | 10.1 | 9.5 | +6% | 76.7 | 43.9 | +75% | 2102 | 3492 |

## v0.5.0 (measured 2026-12-27, before the release)

i3-1215U (2 fast and 4 slow cores, 8 GB), Windows 11, on mains power. `python tasks.py bench-compare`: v0.4.0 built from its tag, the working tree, v0.4.0 once more and PyTorch
2.16.0+cpu (or hand-written C) in random order. Medians, with the fastest and slowest tenth. Below 1 in "Ratio": Scepter is faster. "Against v0.4.0": below 1 is faster than before. Language
models, long prompts and the larger GPT are in [RESULTS-phase5.md](RESULTS-phase5.md).

**`bench-compare` failed for two of 30 rows**, which were more than 5% slower than v0.4.0: `matmul_512` with 8 threads (1.06) and `fib` (1.15).

- **`matmul_512` with 8 threads was 5 to 6% slower than v0.4.0 that night.** The very same program, raced again on the next morning in four sessions of 16 to 36 rounds, was between 2% faster and 2% slower. One part
  of it can be named: since 2026-12-25 every thread starts with a part of a loop of its own and takes work from others when it is done, instead of all taking it from one counter. That costs this product 2 to 3% (0.750
  against 0.736 ms), and makes training the small GPT 1.5% faster in the same race (5% when it was introduced). Choosing by the amount of work was tried, with the counter below 13 million multiplications: `matmul_512`
  was 2% faster (0.737 ms), but GPT training 1.3% slower. It had to win both, so everything stays as it is. The rest of the 5% is not explained; it did not come back.
- **A first explanation was wrong.** On the evening before it said here that half of the loss comes from waiting threads that offer their core to others, a repair for laptops on battery. That was concluded from two
  programs that differed in more than this. Raced again, the time is the same with and without it.
- **`fib` was measured 15% slower.** The machine code of the function is the same in both versions, byte for byte. Only its place in the program is another one: with
  the same function moved by 32 bytes, the fastest of 120 runs went from 28.6 to 26.3 ms. In 150 more runs v0.5 was 3 to 7% slower, with half of the
  single ratios between 0.85 and 1.30, because the whole program takes 38 ms, 12 of them for starting it. Measured again with `fib(39)`, 40 runs at each address: on a fast core the same bytes take 145 ms when the function
  starts at a multiple of 64 and 124 ms when it starts 32 bytes later, because then its loop is not cut by the border of a line. On a slow core all addresses take 252 ms. Loops that always start at a multiple of 64 make
  `fib` 12% faster, but `fannkuch` 7% slower, and 40% on a slow core, which has to execute the padding. With at most 47 bytes of it `fannkuch` still loses 3% there. So nothing was changed.

4 threads:

| | Scepter, ms | PyTorch, ms | Ratio | Against v0.4.0 | v0.4.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.14 (0.12 to 0.18) | 0.20 (0.19 to 0.21) | 0.71 | 1.07 | 1.19 | 180 |
| matmul_512 | 1.02 (0.97 to 1.36) | 1.58 (1.56 to 1.62) | 0.65 | 0.99 | 1.01 | 180 |
| matmul_1024 | 9.85 (9.34 to 12.24) | 13.32 (12.98 to 13.78) | 0.74 | 1.00 | 1.00 | 180 |
| mlp_train | 3.53 (3.28 to 4.32) | 6.76 (5.81 to 7.48) | 0.52 | 0.94 | 0.98 | 60 |
| mlp_infer | 1.03 (0.84 to 1.31) | 1.28 (1.19 to 1.33) | 0.80 | 1.05 | 0.99 | 60 |
| gpt_train | 167.43 (155.79 to 183.38) | 235.08 (226.52 to 256.64) | 0.71 | 1.00 | 0.98 | 120 |
| gpt_infer | 52.32 (49.38 to 60.52) | 74.43 (71.57 to 77.38) | 0.70 | 0.98 | 0.98 | 120 |

6 threads:

| | Scepter, ms | PyTorch, ms | Ratio | Against v0.4.0 | v0.4.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.11 (0.11 to 0.13) | 0.15 (0.15 to 0.16) | 0.77 | 0.93 | 1.00 | 60 |
| matmul_512 | 0.81 (0.75 to 0.85) | 1.09 (1.07 to 1.12) | 0.74 | 0.98 | 1.00 | 60 |
| matmul_1024 | 7.36 (6.59 to 8.34) | 9.02 (8.91 to 9.14) | 0.82 | 0.94 | 1.02 | 60 |
| mlp_train | 3.38 (3.32 to 3.74) | 5.89 (5.24 to 6.24) | 0.57 | 0.92 | 0.99 | 60 |
| mlp_infer | 0.68 (0.67 to 0.70) | 0.98 (0.90 to 1.00) | 0.70 | 0.93 | 0.97 | 60 |
| gpt_train | 129.82 (124.91 to 141.23) | 187.28 (180.51 to 206.47) | 0.69 | 0.96 | 0.98 | 60 |
| gpt_infer | 40.83 (37.63 to 43.55) | 57.98 (57.00 to 73.95) | 0.70 | 1.02 | 1.00 | 60 |

8 threads:

| | Scepter, ms | PyTorch, ms | Ratio | Against v0.4.0 | v0.4.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.12 (0.12 to 0.15) | 0.13 (0.12 to 0.15) | 0.92 | 1.07 | 1.05 | 180 |
| matmul_512 | 0.77 (0.76 to 0.86) | 0.85 (0.84 to 0.91) | 0.91 | 1.06 **slower** | 1.00 | 180 |
| matmul_1024 | 6.44 (6.27 to 7.19) | 6.77 (6.71 to 6.89) | 0.95 | 0.98 | 0.99 | 180 |
| mlp_train | 3.43 (3.35 to 3.60) | 6.02 (5.80 to 6.45) | 0.57 | 1.01 | 0.99 | 60 |
| mlp_infer | 0.66 (0.65 to 0.70) | 0.83 (0.81 to 0.90) | 0.80 | 1.02 | 1.00 | 60 |
| gpt_train | 123.89 (120.19 to 126.93) | 204.80 (185.05 to 211.92) | 0.60 | 0.97 | 1.00 | 60 |
| gpt_infer | 36.32 (35.72 to 37.28) | 50.55 (49.48 to 57.34) | 0.72 | 0.99 | 0.99 | 60 |

Against C (at least 20 timings each, whole programs, in random order):

| | Scepter, ms | C, ms | Ratio | Against v0.4.0 | v0.4.0 against itself | Timings |
| --- | --- | --- | --- | --- | --- | --- |
| nbody | 70.23 (54.16 to 90.85) | 53.71 (44.76 to 78.04) | 1.31 | 1.03 | 1.01 | 20 |
| spectral_norm | 64.81 (47.44 to 105.26) | 46.95 (43.60 to 93.41) | 1.38 | 1.06 | 1.02 | 40 |
| binary_trees | 250.29 (200.92 to 272.17) | 608.96 (505.05 to 743.44) | 0.41 | 1.03 | 1.05 | 20 |
| fannkuch | 229.67 (207.65 to 265.63) | 193.03 (177.95 to 210.07) | 1.19 | 0.98 | 1.02 | 40 |
| mandelbrot | 97.96 (87.49 to 125.28) | 94.03 (81.70 to 122.31) | 1.04 | 1.03 | 1.04 | 60 |
| word_freq | 58.55 (46.87 to 69.12) | 35.65 (26.92 to 38.74) | 1.64 | 1.02 | 1.07 | 60 |
| fib | 39.10 (31.07 to 48.73) | 37.88 (28.99 to 43.20) | 1.03 | 1.15 **slower** | 0.98 | 20 |
| matmul | 113.79 (96.93 to 154.94) | 120.46 (91.78 to 149.33) | 0.94 | 0.98 | 1.00 | 40 |
| matmul2d | 141.76 (122.53 to 230.96) | 128.14 (92.44 to 149.34) | 1.11 | 0.97 | 1.02 | 20 |
| **geometric mean** | | | **1.06** | | | |

Language models, 4 threads, a prompt of 38 tokens, tokens per second, against the better build of llama.cpp b13683. At least 40 timed runs each:

| Model | Format | Writing: Scepter | llama.cpp | | Reading: Scepter | llama.cpp | | Memory, MB: Scepter | llama.cpp |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Q4_K_M | 175 | 162 | +8% | 1705 | 460 | 3.7x | 132 | 152 |
| SmolLM2-135M | Q8_0 | 134 | 131 | +2% | 1730 | 535 | 3.2x | 171 | 182 |
| SmolLM2-135M | Q4_0 | 200 | 195 | +3% | 1815 | 1154 | +57% | 118 | 192 |
| SmolLM2-135M | bf16 | 75 | 72.7 | +3% | 850 | 689 | +23% | 295 | 308 |
| Qwen2.5-0.5B | Q4_K_M | 48.3 | 46.4 | +4% | 465 | 149 | 3.1x | 444 | 493 |
| Qwen2.5-0.5B | Q8_0 | 38.4 | 37.9 | +1% | 512 | 171 | 3.0x | 578 | 595 |
| Qwen2.5-0.5B | bf16 | 21.2 | 20.5 | +3% | 233 | 226 | +3% | 1032 | 1057 |
| Llama-3.2-1B | Q4_K_M | 25.2 | 24.3 | +4% | 208 | 198 | +5% | 864 | 1359 |
| Granite-3.1-1B-A400M | Q4_K_M | 70.6 | 64.2 | +10% | 386 | 189 | 2.0x | 861 | 1470 |
| Llama-3.2-3B | Q4_K_M | 10 | 9.5 | +5% | 74.5 | 54.3 | +37% | 2102 | 3492 |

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
