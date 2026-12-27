# Kaggle, 2026-12-26, commit 4d89dc7

Written by `bench/notebooks/scepter_cloud.ipynb`. Intel Xeon at 2.20 GHz (KVM, 2 cores, 4 threads, 55 MB L3, AVX2 and FMA, **no** VNNI and no AVX-512), 31 GB,
Linux 6.18, clang 18, llama.cpp b13683 built with gcc 13.3 (`GGML_NATIVE=ON`, `GGML_OPENMP=OFF`). 4 threads. Other programs: 1% of one core.

Limits: 24.2 GB/s, 126 GFLOP/s. 15 timed runs each, median (range).

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak |
| --- | --- | --- | --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 21.2 (20.6 to 21.4) | 16.9 | 70% | 60.6 (53.9 to 61.2) | 119 | 94% |
| llama-3.2-1b | llama.cpp, native, q4 | 21.0 (20.3 to 21.3) | 16.8 | 69% | 53.9 (48.5 to 54.1) | 106 | 84% |
| granite-1b-a400m | Scepter, q4 | 49.1 (47.2 to 49.5) | 13.3 | 55% | 117 (113 to 119) | 89 | 71% |
| granite-1b-a400m | llama.cpp, native, q4 | 50.0 (46.1 to 50.3) | 13.6 | 56% | 87.1 (83.6 to 88.0) | 66 | 52% |
| qwen2.5-0.5b | Scepter, q4 | 31.6 (22.7 to 31.8) | 12.4 | 51% | 126 (91 to 129) | 91 | 72% |
| qwen2.5-0.5b | llama.cpp, native, q4 | 32.0 (30.5 to 32.2) | 12.5 | 52% | 80.8 (79.1 to 81.5) | 58 | 46% |
| qwen2.5-0.5b | Scepter, q8 | 38.4 (37.2 to 38.7) | 20.1 | 83% | 126 (102 to 129) | 91 | 72% |
| qwen2.5-0.5b | llama.cpp, native, q8 | 35.0 (33.5 to 35.3) | 18.4 | 76% | 105 (83 to 105) | 76 | 60% |
| smollm2-135m | Scepter, q4 | 89.1 (84.1 to 89.7) | 9.2 | 38% | 393 (365 to 398) | 84 | 67% |
| smollm2-135m | llama.cpp, native, q4 | 95.0 (83.0 to 96.5) | 9.8 | 41% | 248 (237 to 251) | 53 | 42% |
| smollm2-135m | Scepter, q8 | 107 (99 to 109) | 15.3 | 63% | 393 (373 to 396) | 84 | 67% |
| smollm2-135m | llama.cpp, native, q8 | 106 (92 to 108) | 15.2 | 63% | 317 (168 to 323) | 68 | 54% |

Long prompts, tokens per second, and the part of the peak:

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| llama-3.2-1b | Scepter, q4 | 58.4 (57.6 to 61.1), 91% | 68.1 (67.4 to 70.3), 105% | - |
| llama-3.2-1b | llama.cpp, native, q4 | 53.9 (47.2 to 54.4), 84% | 59.6 (59.1 to 60.0), 92% | - |
| qwen2.5-0.5b | Scepter, q8 | 128 (109 to 129), 73% | 141 (138 to 143), 80% | 125 (124 to 126), 71% |
| qwen2.5-0.5b | llama.cpp, native, q8 | 104 (85 to 106), 59% | 103 (102 to 104), 58% | 91.5 (90.8 to 91.6), 52% |
| qwen2.5-0.5b | Scepter, q4 | 126 (124 to 128), 72% | 145 (142 to 146), 82% | 127 (127 to 128), 72% |
| qwen2.5-0.5b | llama.cpp, native, q4 | 80.9 (67.3 to 81.7), 46% | 86.2 (85.3 to 87.2), 49% | 77.8 (77.0 to 78.1), 44% |

smollm2-135m: not measured, the time was up (40 minutes). Against PyTorch: not measured, the tool wanted a file that only the laptop has.

Guesses from the text itself, 64 tokens after each question, temperature 0:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 1.7B, Q4_K_M | chat | 15.9 | 15.3 | **0.96x** | 0.90 to 1.01, median 0.97 | 47% | 1.10 |
| SmolLM2 1.7B, Q4_K_M | code | 14.7 | 16.7 | **1.14x** | 0.96 to 1.39, median 1.13 | 91% | 2.44 |
| SmolLM2 1.7B, Q4_K_M | summary | 14.1 | 13.9 | **0.99x** | 0.76 to 1.36, median 0.98 | 81% | 1.89 |

After all 36 questions the text was the same as without guesses (64 tokens each).

Orb against PyTorch 2.11.0+cpu, 4 threads, 4 rounds of 15 timings, taking turns, milliseconds: median (fastest tenth to slowest tenth). Above 1: Orb is slower.

| | Orb | PyTorch | Ratio | torch.compile | Ratio |
| --- | --- | --- | --- | --- | --- |
| matmul_256 | 0.32 (0.31 to 0.47) | 0.32 (0.30 to 3.36) | 1.01 | - | - |
| matmul_512 | 2.49 (2.48 to 2.53) | 2.30 (2.28 to 2.41) | 1.08 | - | - |
| matmul_1024 | 19.09 (18.91 to 19.66) | 18.32 (18.25 to 18.88) | 1.04 | - | - |
| mlp_train | 5.41 (5.35 to 5.59) | 9.28 (7.51 to 10.46) | 0.58 | - | - |
| mlp_infer | 1.94 (1.93 to 1.96) | 1.83 (1.81 to 1.87) | 1.06 | - | - |
| gpt_train | 281.53 (279.09 to 285.71) | 339.94 (329.53 to 347.31) | 0.83 | 347.16 (340.65 to 356.92) | 0.81 |
| gpt_infer | 90.69 (89.91 to 91.67) | 94.87 (93.43 to 98.38) | 0.96 | 96.24 (92.88 to 99.81) | 0.94 |

`scepter tune --evolve matmul --seconds 600`: 540 variants, none of them wrong. In the final the best was 2.8% faster than the normal kernel (111.8 against 108.8
GFLOP/s); 3% are needed, so nothing changed. The GPT with both builds, 80 timed steps each: 283.8 against 283.1 ms (training), 91.2 against 91.4 ms (forward pass).
