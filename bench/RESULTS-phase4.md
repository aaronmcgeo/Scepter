# Phase 4 benchmarks: Orb and PyTorch on the CPU

Written by `python tasks.py bench-phase4` (bench/phase4/run.py).

- Machine: Intel64 Family 6 Model 154 Stepping 4, GenuineIntel, 8 logical cores, Windows-11-10.0.26200-SP0
- PyTorch 2.16.0+cpu, Scepter release build
- 4 rounds of 15 timings each, taking turns, after 5 warm-up steps and 15 s of rest
- Milliseconds: median (fastest tenth to slowest tenth). Ratio above 1: Orb is slower.

## 6 threads

| | Orb | PyTorch | Ratio |
| --- | --- | --- | --- |
| matmul_256 | 0.12 (0.12 to 0.14) | 0.15 (0.14 to 0.19) | 0.82 |
| matmul_512 | 0.87 (0.80 to 1.15) | 1.15 (1.09 to 1.69) | 0.76 |
| matmul_1024 | 8.36 (7.65 to 10.08) | 9.41 (8.91 to 12.37) | 0.89 |
| mlp_train | 4.22 (3.97 to 4.63) | 6.64 (5.48 to 8.99) | 0.64 |
| mlp_infer | 0.78 (0.74 to 1.02) | 1.08 (0.99 to 1.46) | 0.72 |
| gpt_train | 227.80 (215.08 to 257.12) | 216.37 (193.66 to 249.69) | 1.05 |
| gpt_infer | 66.31 (63.53 to 75.92) | 58.44 (55.88 to 76.25) | 1.13 |

## 8 threads

| | Orb | PyTorch | Ratio |
| --- | --- | --- | --- |
| matmul_256 | 0.12 (0.11 to 0.35) | 0.14 (0.12 to 0.25) | 0.87 |
| matmul_512 | 0.74 (0.73 to 0.87) | 0.93 (0.85 to 1.21) | 0.79 |
| matmul_1024 | 7.46 (6.12 to 9.22) | 7.96 (7.11 to 10.70) | 0.94 |
| mlp_train | 5.17 (3.35 to 8.88) | 7.34 (6.31 to 8.61) | 0.70 |
| mlp_infer | 0.96 (0.65 to 2.76) | 1.13 (0.94 to 1.46) | 0.85 |
| gpt_train | 273.97 (233.48 to 333.55) | 211.20 (193.51 to 267.43) | 1.30 |
| gpt_infer | 75.37 (65.94 to 92.40) | 59.88 (47.32 to 73.04) | 1.26 |

## Analysis

**The target of 200 ms for the GPT training step is not met.** The median is 228 ms with 6 threads and 274 ms
with 8; PyTorch needs 216 and 211 ms. The smaller network (`mlp`) and plain matrix products are faster than
PyTorch with both thread counts.

**With 8 threads Scepter is slower and less steady than with 6** (233 to 334 ms for the GPT step). The
processor (i3-1215U) has two fast cores that each run two threads, and four slow ones. PyTorch does not
lose time with 8 threads. The cause on our side is not known.

An earlier, shorter comparison without rests gave 228 ms in one round and 318 ms in the next, while PyTorch
stayed at 284 and 278 ms. With 6 threads and rests that did not happen again; its cause is not known either.

Where the time of the GPT goes (one run with 6 threads, `SCEPTER_CFLAGS=-DSCT_PROFILE`, training and
inference together):

| Share | What |
| --- | --- |
| 54% | matrix products; 10% are the many small ones inside attention |
| 43% | operations on each number: adding, softmax, GELU, layer norm, copies |
| 3% | entries below 0.5% |

What this suggests for later: there is no single large cost besides the matrix products. The rest is many
passes over tensors that are larger than the caches, some of which still run one operation at a time.

How to read the numbers: this is one laptop, with other programs open but idle. The range leaves out the
fastest and slowest tenth, so single slow steps are not shown.
