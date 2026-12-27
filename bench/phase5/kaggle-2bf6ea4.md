# Kaggle, 2026-12-27, commit 2bf6ea4

Written by `bench/notebooks/scepter_cloud.ipynb`: the code of v0.5.0, apart from how the highest use of memory is read on Linux. Intel Xeon at 2.20 GHz (KVM, 2 cores, 4 threads, 55 MB L3, AVX2 and FMA, **no** VNNI and no
AVX-512), 31 GB, Linux 6.18, clang 18, llama.cpp b13683 built with gcc 13.3 (`GGML_NATIVE=ON`, `GGML_OPENMP=OFF`). 4 threads. Other programs: 1% of one core.
Scepter used its `avx2` kernels: programs are built for the machine they run on, and this one has nothing newer.

It is the same kind of machine as [the day before](kaggle-4d89dc7.md), but this time it computed 150 GFLOP/s and not 126. So compare the engines within a table, not the two days.

Limits: 25.1 GB/s, 150 GFLOP/s. 15 timed runs each, median (range). A prompt of 38 tokens.

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak | First token, ms | Memory, MB | GHz |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 22.5 (22.0 to 22.7) | 18.0 | 72% | 69.3 (55.8 to 69.8) | 136 | 91% | 548 | 860 | 2.6 (2.5 to 2.7) |
| llama-3.2-1b | llama.cpp, native, q4 | 20.6 (20.1 to 20.8) | 16.5 | 66% | 51.1 (45.9 to 51.4) | 100 | 67% | 743 | 1363 | 2.7 (2.6 to 2.7) |
| granite-1b-a400m | Scepter, q4 | 52.8 (51.0 to 53.1) | 14.3 | 57% | 141 (136 to 143) | 107 | 71% | 270 | 856 | 2.6 (2.6 to 2.6) |
| granite-1b-a400m | llama.cpp, native, q4 | 48.7 (45.2 to 49.1) | 13.2 | 53% | 89.4 (55.6 to 90.4) | 68 | 45% | 425 | 1470 | 2.6 (2.6 to 2.7) |
| qwen2.5-0.5b | Scepter, q4 | 35.2 (34.1 to 35.4) | 13.8 | 55% | 140 (138 to 144) | 101 | 68% | 271 | wrong ¹ | 2.6 (2.6 to 2.7) |
| qwen2.5-0.5b | llama.cpp, native, q4 | 33.0 (16.7 to 33.3) | 12.9 | 51% | 84.8 (38.7 to 85.7) | 61 | 41% | 448 | 593 | 2.7 (2.6 to 2.7) |
| qwen2.5-0.5b | Scepter, q8 | 39.2 (38.1 to 40.0) | 20.6 | 82% | 140 (136 to 143) | 102 | 68% | 270 | wrong ¹ | 2.6 (2.6 to 2.7) |
| qwen2.5-0.5b | llama.cpp, native, q8 | 34.3 (32.2 to 34.7) | 18.0 | 72% | 112 (108 to 112) | 81 | 54% | 340 | 745 | 2.6 (2.6 to 2.7) |
| smollm2-135m | Scepter, q4 | 97.7 (89.8 to 98.2) | 10.1 | 40% | 415 (403 to 419) | 89 | 59% | 92 | wrong ¹ | 2.6 (2.6 to 2.7) |
| smollm2-135m | llama.cpp, native, q4 | 96.1 (86.0 to 97.6) | 9.9 | 40% | 261 (258 to 266) | 56 | 37% | 145 | 157 | 2.6 (2.6 to 2.7) |
| smollm2-135m | Scepter, q8 | 110 (100 to 111) | 15.6 | 62% | 420 (298 to 423) | 90 | 60% | 91 | wrong ¹ | 2.6 (2.5 to 2.7) |
| smollm2-135m | llama.cpp, native, q8 | 102 (100 to 105) | 14.6 | 58% | 337 (330 to 342) | 72 | 48% | 113 | 187 | 2.6 (2.6 to 2.7) |

- **Writing: 2 to 14% ahead** of llama.cpp in every row. The day before, with older code, SmolLM2 Q4_K_M was 6% behind.
- **Reading: 25 to 65% ahead.**

¹ The notebook said 713 MB for all four. On Linux, `getrusage` gives a new program the peak of the one that started it, here of the Python tool. Found with this table and corrected for v0.5.0. The two rows above may be a little
too high for the same reason.

Against PyTorch 2.11.0+cpu, `transformers` 5.20.2 (limits: 25.4 GB/s, 151 GFLOP/s):

| Model | Engine | Writing, tokens/s | Reading, tokens/s | First token, ms | Memory, MB | GHz |
| --- | --- | --- | --- | --- | --- | --- |
| smollm2-135m | Scepter, bf16 | 71.9 (51.6 to 72.9) | 390 (293 to 395) | 97 | 291 | 2.6 (1.2 to 2.7) |
| smollm2-135m | PyTorch, f32 | 17.5 (17.2 to 18.1) | 254 (210 to 266) | 150 | 1073 | 2.7 (1.1 to 2.7) |

Long prompts, tokens per second, and the part of the peak (150 to 151 GFLOP/s):

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 68.9 (61.0 to 70.1), 90% | 72.7 (70.0 to 73.4), 94% | - |
| llama-3.2-1b | llama.cpp, native, q4 | 50.9 (45.7 to 51.2), 66% | 55.9 (54.4 to 56.4), 73% | - |
| qwen2.5-0.5b | Scepter, q8 | 141 (114 to 143), 67% | 145 (142 to 146), 69% | 129 (128 to 129), 61% |
| qwen2.5-0.5b | llama.cpp, native, q8 | 112 (87 to 112), 53% | 110 (107 to 111), 52% | 96.9 (95.5 to 97.3), 46% |
| qwen2.5-0.5b | Scepter, q4 | 141 (135 to 144), 67% | 148 (145 to 149), 70% | 131 (128 to 132), 62% |
| qwen2.5-0.5b | llama.cpp, native, q4 | 84.8 (70.8 to 85.9), 41% | 93.1 (88.6 to 93.8), 44% | 82.7 (78.7 to 83.1), 39% |
| smollm2-135m | Scepter, q8 | 421 (408 to 426), 60% | 409 (344 to 414), 58% | 314 (307 to 318), 44% |
| smollm2-135m | llama.cpp, native, q8 | 336 (285 to 339), 48% | 309 (291 to 311), 44% | 235 (232 to 237), 33% |
| smollm2-135m | Scepter, q4 | 411 (220 to 420), 59% | 418 (402 to 424), 59% | 318 (311 to 321), 45% |
| smollm2-135m | llama.cpp, native, q4 | 263 (249 to 268), 38% | 258 (247 to 261), 37% | 202 (201 to 203), 29% |

Guesses from the text itself (labelled: no other row uses them), 64 tokens after each question, temperature 0:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 1.7B, Q4_K_M | chat | 16.5 | 16.5 | **1.00x** | 0.95 to 1.03, median 1.00 | 48% | 1.10 |
| SmolLM2 1.7B, Q4_K_M | code | 14.7 | 19.8 | **1.35x** | 1.05 to 1.87, median 1.36 | 92% | 2.49 |

The day before, with a fixed cost for checking a guess, these two were 0.96 and 1.14.

## A second run

The same notebook, started two minutes later on another machine of the same kind, which computed 170 GFLOP/s and read 26.0 GB/s from memory. 15 timed runs each, median (range):

| Model | Engine | Writing, tokens/s | Reading 38 tokens, tokens/s | First token, ms |
| --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 24.4 (23.8 to 24.8) | 78.0 (70.7 to 78.9) | 487 |
| llama-3.2-1b | llama.cpp, native, q4 | 21.5 (17.0 to 22.0) | 57.2 (51.7 to 57.5) | 664 |
| granite-1b-a400m | Scepter, q4 | 58.2 (36.6 to 59.2) | 158 (134 to 162) | 240 |
| granite-1b-a400m | llama.cpp, native, q4 | 51.9 (35.3 to 52.7) | 101 (84 to 102) | 376 |
| qwen2.5-0.5b | Scepter, q4 | 38.7 (37.3 to 39.0) | 159 (153 to 161) | 239 |
| qwen2.5-0.5b | llama.cpp, native, q4 | 35.6 (33.9 to 36.0) | 94.9 (91.4 to 95.8) | 401 |
| qwen2.5-0.5b | Scepter, q8 | 40.8 (39.5 to 41.5) | 158 (127 to 161) | 241 |
| qwen2.5-0.5b | llama.cpp, native, q8 | 35.9 (34.0 to 36.3) | 123 (90 to 125) | 309 |
| smollm2-135m | Scepter, q4 | 106 (100 to 109) | 456 (402 to 465) | 83 |
| smollm2-135m | llama.cpp, native, q4 | 102 (90 to 104) | 273 (259 to 295) | 139 |
| smollm2-135m | Scepter, q8 | 114 (110 to 118) | 457 (417 to 470) | 83 |
| smollm2-135m | llama.cpp, native, q8 | 105 (92 to 107) | 340 (285 to 368) | 112 |
| smollm2-135m | Scepter, bf16 | 72.5 (33.6 to 76.0) | 424 (166 to 434) | 90 |
| smollm2-135m | PyTorch, f32 | 18.2 (17.1 to 18.9) | 272 (225 to 281) | 140 |

Writing 4 to 14% and reading 28 to 67% ahead of llama.cpp. Long prompts, tokens per second and the part of the peak:

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 77.7 (71.0 to 78.5), 90% | 80.5 (77.5 to 82.6), 92% | - |
| llama-3.2-1b | llama.cpp, native, q4 | 56.8 (51.4 to 57.3), 65% | 62.6 (61.2 to 63.2), 72% | - |
| qwen2.5-0.5b | Scepter, q8 | 155 (147 to 159), 66% | 161 (159 to 163), 68% | 144 (143 to 145), 61% |
| qwen2.5-0.5b | llama.cpp, native, q8 | 121 (109 to 124), 52% | 123 (121 to 124), 52% | 108 (103 to 109), 45% |
| qwen2.5-0.5b | Scepter, q4 | 156 (123 to 159), 66% | 164 (160 to 167), 69% | 147 (146 to 148), 62% |
| qwen2.5-0.5b | llama.cpp, native, q4 | 95.0 (76.4 to 95.9), 40% | 103 (100 to 104), 43% | 92.1 (87.6 to 92.7), 39% |
| smollm2-135m | Scepter, q8 | 417 (327 to 456), 53% | 450 (401 to 460), 57% | 345 (329 to 351), 44% |
| smollm2-135m | llama.cpp, native, q8 | 350 (188 to 377), 45% | 337 (318 to 345), 43% | 253 (238 to 264), 32% |
| smollm2-135m | Scepter, q4 | 392 (374 to 432), 50% | 455 (436 to 463), 58% | 344 (325 to 354), 43% |
| smollm2-135m | llama.cpp, native, q4 | 272 (250 to 292), 35% | 284 (266 to 290), 36% | 219 (206 to 225), 28% |

Guesses from the text itself, 64 tokens after each question, temperature 0:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 1.7B, Q4_K_M | chat | 17.7 | 17.7 | **1.00x** | 0.96 to 1.06, median 0.99 | 48% | 1.10 |
| SmolLM2 1.7B, Q4_K_M | code | 15.6 | 21.1 | **1.35x** | 1.08 to 1.88, median 1.39 | 92% | 2.49 |
| SmolLM2 1.7B, Q4_K_M | summary | 15.1 | 17.2 | **1.14x** | 0.89 to 1.64, median 1.08 | 79% | 1.92 |

After all 36 questions the text was the same as without guesses (64 tokens each). Temperature 0.7:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 1.7B, Q4_K_M | chat | 17.8 | 17.8 | **1.00x** | 0.98 to 1.09, median 0.99 | 45% | 1.08 |
| SmolLM2 1.7B, Q4_K_M | code | 15.9 | 18.1 | **1.14x** | 0.84 to 1.78, median 1.08 | 82% | 1.75 |
| SmolLM2 1.7B, Q4_K_M | summary | 15.0 | 16.6 | **1.10x** | 0.82 to 1.60, median 1.11 | 76% | 1.86 |

Orb against PyTorch 2.11.0+cpu, 4 threads, 4 rounds of 15 timings, taking turns, milliseconds: median (fastest tenth to slowest tenth). Above 1: Orb is slower.

| | Orb | PyTorch | Ratio | torch.compile | Ratio |
| --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.30 (0.26 to 0.37) | 0.25 (0.23 to 0.32) | 1.20 | - | - |
| matmul_512 | 2.18 (2.06 to 2.33) | 1.89 (1.85 to 2.06) | 1.15 | - | - |
| matmul_1024 | 15.76 (15.38 to 16.76) | 14.98 (14.76 to 15.35) | 1.05 | - | - |
| mlp_train | 5.05 (4.89 to 5.32) | 9.45 (9.04 to 10.18) | 0.53 | - | - |
| mlp_infer | 1.65 (1.60 to 1.82) | 1.59 (1.55 to 1.77) | 1.04 | - | - |
| gpt_train | 245.97 (240.48 to 251.86) | 297.47 (283.19 to 314.96) | 0.83 | 297.43 (290.94 to 306.82) | 0.83 |
| gpt_infer | 77.97 (76.50 to 81.69) | 81.47 (79.84 to 86.86) | 0.96 | 78.67 (77.18 to 80.44) | 0.99 |

**Behind PyTorch here: single products of matrices, by 5 to 20%, and using the small network, by 4%.** Ahead: training, and the GPT.

`scepter tune --evolve matmul --seconds 600`: 583 variants, none of them wrong. In the final the best was 4.0% faster than the normal kernel (138.4 against 133.1 GFLOP/s), so it is used on that computer. The GPT with both
builds, 80 timed steps each: 249.6 against 243.3 ms (training, 1.03 times as fast), 80.0 against 76.0 ms (forward pass, 1.05 times). The day before, the search found nothing above its limit of 3%.
