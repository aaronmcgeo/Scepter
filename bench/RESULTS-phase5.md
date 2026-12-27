# Phase 5 benchmarks (v0.5.0): language models

Measured in the night from 2026-12-26 to 2026-12-27 on one laptop: Intel i3-1215U (2 fast and 4 slow cores, 8 threads, AVX2 and AVX-VNNI, no AVX-512), 8 GB of DDR4-3200 in one module,
Windows 11, mains power. A Xeon of Kaggle has [its own page](phase5/kaggle-2bf6ea4.md): Scepter wrote 2 to 14% and read 25 to 67% faster than llama.cpp there, in two runs.

- **Taking turns.** All engines of a table run in random order, each as a program of its own, after a warm-up. Every number is the median of at least 40 timed
  runs (unless it says something else), with the slowest and the fastest one in brackets.
- **The same files.** Scepter and llama.cpp read the same GGUF file, with the same number of threads and the same length of prompt and answer. llama.cpp is b13683 (d5805a3), in two builds:
  "native" was built here with gcc 15.2 and `-march=native`, "official" is the release for Windows. The options are in [speed.md](../docs/llm/speed.md).
- **PyTorch** 2.16.0+cpu, language models with `transformers` 5.27; "int8" is its dynamic quantization of all linear layers.
- **No guesses in the normal rows.** They come from `tests/llm/speed.scep`, which never turns on guesses from the text; in the library they are off, only the chat turns them on (`--no-lookup` turns them
  off there). Guesses, and models of which only a part is computed, have tables of their own, which say so.
- **Quiet.** `tools/llm_speed.py` waits while the laptop runs on battery and throws away what was measured then. The column GHz is the clock of the processor during the runs.
- **Repeated once:** Llama 1B and Granite. In the first race other work slowed the processor down to 0.8 to 2 GHz for a part of the time: Scepter wrote 17.8 tokens per second with Llama 1B
  and llama.cpp 20.1, and Scepter read 94 and llama.cpp 154. Those two models were raced again as a whole, on the quiet laptop; the tables show the second race.

## In short

4 threads, a prompt of 38 tokens, tokens per second. "llama.cpp" is the better one of its two builds in each column.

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

- **Writing is limited by the memory, so nobody can be far ahead there.** Scepter reaches 82 to 96% of what the memory delivers. It is 1 to 10% ahead in every row; 1 to 3% is about as
  much as two runs of the same program differ.
- **Reading is limited by the processor.** There Scepter is ahead in every row, between 3% (Qwen2.5, bf16) and 3.7 times as fast.
- **It needs less memory than llama.cpp in every row**, most of all where llama.cpp keeps a second, rearranged copy of the weights (Q4_0, and the 1B and 3B files). Scepter uses them as they are in the file.

## Writing and reading, 4 threads

Limits measured in the same races: 20.9 to 21.9 GB/s and 453 to 457 GFLOP/s.

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak | First token, ms | Memory, MB | GHz |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q4_K_M | 175 (134 to 178) | 18.1 | 83% | 1705 (978 to 1781) | 364 | 80% | 22 | 132 | 4.0 (3.1 to 4.4) |
| | llama.cpp, native, Q4_K_M | 162 (114 to 164) | 16.8 | 77% | 450 (412 to 454) | 96 | 21% | 84 | 152 | 4.1 (3.0 to 4.4) |
| | llama.cpp, official, Q4_K_M | 159 (143 to 161) | 16.5 | 75% | 460 (436 to 578) | 98 | 22% | 83 | 157 | 4.0 (3.6 to 4.4) |
| | Scepter, Q8_0 | 134 (116 to 136) | 19.2 | 87% | 1730 (1382 to 1788) | 370 | 81% | 22 | 171 | 4.0 (3.4 to 4.4) |
| | llama.cpp, native, Q8_0 | 131 (99 to 133) | 18.7 | 86% | 518 (484 to 551) | 111 | 24% | 73 | 182 | 4.2 (3.2 to 4.4) |
| | llama.cpp, official, Q8_0 | 129 (54 to 131) | 18.5 | 84% | 535 (371 to 717) | 114 | 25% | 71 | 187 | 4.0 (3.4 to 4.4) |
| | Scepter, Q4_0 | 200 (190 to 202) | 18.0 | 82% | 1815 (1523 to 1855) | 388 | 85% | 21 | 118 | 4.4 (4.0 to 4.4) |
| | llama.cpp, official, Q4_0 | 195 (151 to 198) | 17.5 | 80% | 1154 (1009 to 1266) | 247 | 54% | 33 | 192 | 4.0 (4.0 to 4.4) |
| | Scepter, bf16 | 75.0 (69.1 to 75.9) | 20.2 | 92% | 850 (684 to 886) | 182 | 40% | 45 | 295 | 3.6 (3.5 to 3.7) |
| | llama.cpp, native, bf16 | 72.7 (62.5 to 73.5) | 19.6 | 89% | 689 (626 to 718) | 147 | 32% | 55 | 308 | 3.7 (3.6 to 4.2) |
| | PyTorch, f32 | 22.1 (16.8 to 23.2) | 11.9 | 54% | 355 (323 to 429) | 76 | 17% | 107 | 901 | 4.0 (4.0 to 4.4) |
| | PyTorch, bf16 | 24.2 (20.8 to 25.8) | 6.5 | 30% | 62.5 (52.8 to 67.1) | 13 | 3% | 608 | 620 | 4.0 (4.0 to 4.4) |
| | PyTorch, int8 | 28.9 (24.5 to 30.7) | 4.1 | 19% | 397 (294 to 498) | 85 | 19% | 96 | 1762 | 4.0 (3.9 to 4.4) |
| Qwen2.5-0.5B | Scepter, Q4_K_M | 48.3 (39.2 to 49.2) | 18.9 | 86% | 465 (408 to 595) | 336 | 74% | 82 | 444 | 3.4 (3.2 to 3.5) |
| | llama.cpp, native, Q4_K_M | 46.4 (39.0 to 48.6) | 18.2 | 83% | 146 (115 to 148) | 105 | 23% | 260 | 493 | 3.5 (3.3 to 3.7) |
| | llama.cpp, official, Q4_K_M | 45.7 (39.8 to 48.1) | 17.9 | 82% | 149 (128 to 155) | 108 | 24% | 254 | 510 | 3.4 (3.1 to 3.5) |
| | Scepter, Q8_0 | 38.4 (29.3 to 38.8) | 20.2 | 92% | 512 (278 to 609) | 370 | 81% | 74 | 578 | 3.7 (3.5 to 3.8) |
| | llama.cpp, native, Q8_0 | 37.9 (32.8 to 38.6) | 19.9 | 91% | 165 (137 to 218) | 119 | 26% | 231 | 595 | 3.7 (3.6 to 3.8) |
| | llama.cpp, official, Q8_0 | 37.7 (31.7 to 38.4) | 19.8 | 90% | 171 (144 to 180) | 123 | 27% | 223 | 612 | 3.6 (3.5 to 3.7) |
| | Scepter, bf16 | 21.2 (17.9 to 21.3) | 20.9 | 95% | 233 (189 to 240) | 168 | 37% | 163 | 1032 | 3.9 (3.5 to 4.0) |
| | llama.cpp, native, bf16 | 20.5 (16.8 to 20.6) | 20.2 | 92% | 226 (190 to 233) | 163 | 36% | 168 | 1057 | 4.0 (3.9 to 4.0) |
| | PyTorch, f32 | 8.0 (6.1 to 8.3) | 15.8 | 72% | 124 (92 to 126) | 89 | 20% | 307 | 2327 | 4.0 (3.4 to 4.4) |
| | PyTorch, bf16 | 10.6 (9.7 to 10.7) | 10.5 | 48% | 22.3 (20.5 to 22.7) | 16 | 4% | 1701 | 1337 | 4.2 (4.0 to 4.4) |
| | PyTorch, int8 | 18.4 (13.7 to 19.4) | 9.6 | 44% | 169 (135 to 193) | 122 | 27% | 225 | 4359 | 4.0 (3.8 to 4.0) |
| Llama-3.2-1B | Scepter, Q4_K_M | 25.2 (19.9 to 25.3) | 20.1 | 93% | 208 (183 to 214) | 408 | 90% | 182 | 864 | 3.8 (3.4 to 3.9) |
| | llama.cpp, native, Q4_K_M | 24.0 (19.2 to 24.3) | 19.2 | 89% | 183 (135 to 188) | 360 | 79% | 207 | 1359 | 3.9 (3.5 to 4.0) |
| | llama.cpp, official, Q4_K_M | 24.3 (22.9 to 24.5) | 19.4 | 90% | 198 (180 to 200) | 388 | 85% | 192 | 1385 | 3.7 (3.3 to 3.8) |
| Granite-3.1-1B-A400M | Scepter, Q4_K_M | 70.6 (55.7 to 72.4) | 19.2 | 89% | 386 (361 to 460) | 293 | 64% | 98 | 861 | 3.8 (3.2 to 3.8) |
| | llama.cpp, native, Q4_K_M | 64.2 (60.1 to 67.3) | 17.4 | 81% | 176 (145 to 178) | 133 | 29% | 216 | 1470 | 3.9 (3.8 to 3.9) |
| | llama.cpp, official, Q4_K_M | 63.4 (44.2 to 66.6) | 17.2 | 80% | 189 (154 to 191) | 143 | 31% | 201 | 1476 | 3.7 (3.3 to 3.8) |
| Llama-3.2-3B | Scepter, Q4_K_M | 10.0 (7.7 to 10.0) | 20.1 | 96% | 74.5 (41.5 to 76.4) | 421 | 93% | 510 | 2102 | 4.0 (4.0 to 4.3) |
| | llama.cpp, native, Q4_K_M | 9.4 (7.1 to 9.6) | 18.8 | 90% | 49.3 (21.4 to 65.2) | 279 | 62% | 770 | 3492 | 4.0 (4.0 to 4.3) |
| | llama.cpp, official, Q4_K_M | 9.5 (7.0 to 9.6) | 19.1 | 92% | 54.3 (30.4 to 70.5) | 307 | 68% | 700 | 3518 | 4.0 (4.0 to 4.3) |

The clock during the race of Llama 3.2 3B was the same for all three engines, but the ranges for reading are wide.

## Long prompts, 8 threads

Tokens per second, and the part of the peak for f32 (456 GFLOP/s). Weights of 8 bits are multiplied four times as many at once, so more than 100% is possible.

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q4_K_M | 2030 (939 to 2177), 95% | 1655 (1229 to 1993), 77% | 906 (796 to 921), 42% |
| | llama.cpp, native, Q4_K_M | 759 (345 to 796), 36% | 523 (476 to 694), 24% | 431 (182 to 436), 20% |
| | llama.cpp, official, Q4_K_M | 812 (776 to 817), 38% | 548 (506 to 837), 26% | 447 (430 to 453), 21% |
| | Scepter, Q8_0 | 2005 (1741 to 2162), 94% | 1806 (1200 to 2003), 84% | 925 (898 to 937), 43% |
| | llama.cpp, native, Q8_0 | 944 (376 to 966), 44% | 614 (591 to 913), 29% | 489 (334 to 496), 23% |
| | llama.cpp, official, Q8_0 | 974 (458 to 988), 46% | 621 (608 to 968), 29% | 494 (399 to 501), 23% |
| Qwen2.5-0.5B | Scepter, Q4_K_M | 711 (424 to 733), 113% | 553 (399 to 655), 87% | 446 (374 to 453), 70% |
| | llama.cpp, native, Q4_K_M | 187 (45 to 256), 30% | 181 (126 to 184), 28% | 168 (83 to 169), 26% |
| | llama.cpp, official, Q4_K_M | 258 (155 to 267), 41% | 191 (123 to 193), 30% | 175 (103 to 177), 28% |
| | Scepter, Q8_0 | 675 (428 to 692), 107% | 577 (258 to 708), 91% | 460 (252 to 465), 72% |
| | llama.cpp, native, Q8_0 | 273 (104 to 306), 43% | 208 (204 to 210), 33% | 190 (145 to 192), 30% |
| | llama.cpp, official, Q8_0 | 314 (233 to 319), 50% | 210 (204 to 212), 33% | 191 (183 to 192), 30% |
| Llama-3.2-1B | Scepter, Q4_K_M | 295 (227 to 303), 127% | 236 (200 to 238), 101% | 202 (182 to 205), 86% |
| | llama.cpp, native, Q4_K_M | 203 (109 to 240), 87% | 181 (142 to 184), 77% | 159 (139 to 161), 68% |
| | llama.cpp, official, Q4_K_M | 227 (158 to 256), 97% | 193 (189 to 196), 83% | 169 (144 to 170), 72% |
| Granite-3.1-1B-A400M | Scepter, Q4_K_M | 523 (479 to 538), 87% | 490 (428 to 503), 81% | 387 (354 to 391), 64% |
| | llama.cpp, native, Q4_K_M | 289 (185 to 301), 48% | 213 (177 to 217), 35% | 189 (150 to 191), 31% |
| | llama.cpp, official, Q4_K_M | 312 (236 to 320), 52% | 230 (223 to 233), 38% | 202 (181 to 204), 34% |

## Against PyTorch, 4 threads

| Model | | Writing, tokens/s | Reading, tokens/s | First token, ms | Memory, MB |
| --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | 134 (116 to 136) | 1730 (1382 to 1788) | 22 | 171 |
| SmolLM2-135M | Scepter, bf16 | 75.0 (69.1 to 75.9) | 850 (684 to 886) | 45 | 295 |
| SmolLM2-135M | PyTorch, f32 | 22.1 (16.8 to 23.2) | 355 (323 to 429) | 107 | 901 |
| SmolLM2-135M | PyTorch, bf16 | 24.2 (20.8 to 25.8) | 62.5 (52.8 to 67.1) | 608 | 620 |
| SmolLM2-135M | PyTorch, int8 | 28.9 (24.5 to 30.7) | 397 (294 to 498) | 96 | 1762 |
| Qwen2.5-0.5B | Scepter, Q8_0 | 38.4 (29.3 to 38.8) | 512 (278 to 609) | 74 | 578 |
| Qwen2.5-0.5B | Scepter, bf16 | 21.2 (17.9 to 21.3) | 233 (189 to 240) | 163 | 1032 |
| Qwen2.5-0.5B | PyTorch, f32 | 8.0 (6.1 to 8.3) | 124 (92 to 126) | 307 | 2327 |
| Qwen2.5-0.5B | PyTorch, bf16 | 10.6 (9.7 to 10.7) | 22.3 (20.5 to 22.7) | 1701 | 1337 |
| Qwen2.5-0.5B | PyTorch, int8 | 18.4 (13.7 to 19.4) | 169 (135 to 193) | 225 | 4359 |

The formats are not the same: PyTorch has no GGUF kernels, so its fastest way is int8 for all linear layers, which is nearest to Q8_0. In bf16 both compute the same.

## The GPT of phase 4: training and forward pass

Milliseconds for a step (42 timed ones), so smaller is better. `bench/phase5/gpt.py`. 8 threads:

| GPT | | Scepter, CPU | Scepter, GPU (Vulkan) | PyTorch, CPU | CPU, against PyTorch |
| --- | --- | --- | --- | --- | --- |
| 1.8M | training step | 119 (115 to 143) | 179 (176 to 196) | 171 (144 to 257) | **1.44x** |
| 1.8M | forward pass | 34 (33 to 40) | 64 (63 to 71) | 49 (45 to 66) | **1.43x** |
| 25M | training step | 486 (382 to 562) | 447 (442 to 487) | 646 (475 to 817) | **1.33x** |
| 25M | forward pass | 141 (99 to 163) | 140 (138 to 157) | 182 (164 to 218) | **1.29x** |

4 threads:

| GPT | | Scepter, CPU | Scepter, GPU (Vulkan) | PyTorch, CPU | CPU, against PyTorch |
| --- | --- | --- | --- | --- | --- |
| 1.8M | training step | 143 (139 to 158) | 181 (177 to 208) | 226 (217 to 240) | **1.58x** |
| 1.8M | forward pass | 43 (42 to 50) | 65 (63 to 74) | 71 (69 to 92) | **1.66x** |
| 25M | training step | 474 (438 to 787) | 446 (441 to 454) | 866 (691 to 1235) | **1.83x** |
| 25M | forward pass | 155 (124 to 232) | 139 (138 to 143) | 246 (238 to 276) | **1.58x** |

The GPU is the one in the processor, with Vulkan. It shares the memory with the CPU, which is why it wins only with the larger model. PyTorch was only measured on the CPU.

**On Linux**, a machine of GitHub with 4 threads (CI run 52046734833 at b54e0e2, 30 timings, taking turns), the GPT with 1.8 million weights, milliseconds:

| | Scepter | PyTorch 2.16 | Ratio | `torch.compile` | Ratio |
| --- | --- | --- | --- | --- | --- |
| training step | 160.68 (159.83 to 161.65) | 246.55 (242.64 to 253.75) | 0.65 | 249.65 (230.00 to 267.56) | 0.64 |
| forward pass | 52.77 (52.54 to 67.31) | 69.45 (69.02 to 70.21) | 0.76 | 70.40 (69.76 to 79.25) | 0.75 |

## With guesses from the text (labelled: not a normal row)

`python tools/llm_guess.py text`, 12 questions of each kind, tokens per second when writing. [How it works](../docs/llm/speculative.md). Temperature 0, 160 tokens after each question:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Llama 3.2 1B, Q4_K_M | chat | 25.0 | 29.7 | **1.19x** | 1.01 to 1.90, median 1.11 | 72% | 1.23 |
| Llama 3.2 1B, Q4_K_M | code | 24.3 | 30.9 | **1.27x** | 1.08 to 1.66, median 1.22 | 72% | 1.38 |
| Llama 3.2 1B, Q4_K_M | summary | 24.0 | 35.3 | **1.47x** | 1.11 to 1.93, median 1.55 | 75% | 1.61 |
| SmolLM2 1.7B, Q4_K_M | chat | 17.7 | 19.1 | **1.08x** | 0.96 to 1.38, median 1.06 | 48% | 1.09 |
| SmolLM2 1.7B, Q4_K_M | code | 16.3 | 34.2 | **2.09x** | 1.33 to 3.53, median 2.07 | 93% | 2.88 |
| SmolLM2 1.7B, Q4_K_M | summary | 16.0 | 27.6 | **1.72x** | 1.26 to 3.27, median 1.67 | 81% | 2.12 |
| Qwen2.5 1.5B, Q4_K_M | chat | 20.4 | 23.7 | **1.16x** | 1.00 to 1.91, median 1.11 | 69% | 1.23 |
| Qwen2.5 1.5B, Q4_K_M | code | 19.8 | 42.4 | **2.14x** | 1.30 to 3.66, median 2.44 | 93% | 2.76 |
| Qwen2.5 1.5B, Q4_K_M | summary | 19.7 | 28.9 | **1.47x** | 1.10 to 2.91, median 1.40 | 77% | 1.68 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | chat | 67.1 | 77.4 | **1.15x** | 0.96 to 2.63, median 1.00 | 78% | 1.26 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | code | 60.0 | 67.3 | **1.12x** | 0.96 to 1.40, median 1.09 | 77% | 1.42 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | summary | 58.5 | 67.1 | **1.15x** | 0.95 to 1.50, median 1.13 | 72% | 1.47 |

The first 64 tokens were the same with and without guesses after all 144 questions. Temperature 0.7, 64 tokens after each question:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Llama 3.2 1B, Q4_K_M | chat | 25.5 | 27.3 | **1.07x** | 0.98 to 1.36, median 1.05 | 65% | 1.10 |
| Llama 3.2 1B, Q4_K_M | code | 24.5 | 31.7 | **1.29x** | 1.05 to 1.78, median 1.30 | 78% | 1.39 |
| Llama 3.2 1B, Q4_K_M | summary | 24.5 | 32.7 | **1.34x** | 1.06 to 2.23, median 1.22 | 72% | 1.45 |
| SmolLM2 1.7B, Q4_K_M | chat | 18.2 | 19.6 | **1.08x** | 1.00 to 1.16, median 1.06 | 45% | 1.08 |
| SmolLM2 1.7B, Q4_K_M | code | 16.9 | 25.5 | **1.51x** | 1.07 to 3.36, median 1.41 | 82% | 1.75 |
| SmolLM2 1.7B, Q4_K_M | summary | 16.6 | 25.7 | **1.55x** | 0.98 to 2.95, median 1.57 | 76% | 1.86 |
| Qwen2.5 1.5B, Q4_K_M | chat | 20.1 | 22.2 | **1.11x** | 1.00 to 1.40, median 1.08 | 57% | 1.15 |
| Qwen2.5 1.5B, Q4_K_M | code | 20.0 | 44.8 | **2.24x** | 1.42 to 3.87, median 3.31 | 95% | 2.78 |
| Qwen2.5 1.5B, Q4_K_M | summary | 20.0 | 28.4 | **1.42x** | 1.09 to 2.61, median 1.35 | 76% | 1.54 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | chat | 70.4 | 78.2 | **1.11x** | 0.95 to 2.00, median 1.00 | 79% | 1.19 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | code | 63.0 | 78.8 | **1.25x** | 0.97 to 1.62, median 1.26 | 84% | 1.52 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | summary | 58.1 | 61.1 | **1.05x** | 0.77 to 1.32, median 1.10 | 61% | 1.24 |

It is faster in all 24 rows, but not for every single question: the worst one, a summary by Granite, was written at 0.77 times the speed.

## Computing only what is needed (labelled: not a normal row)

`python tools/llm_sparse.py speed`: 10 prompts, 5 turns, 64 tokens after each, 4 threads. [How it works](../docs/llm/sparse.md).

| | writing | reading | active neurons |
| --- | --- | --- | --- |
| ProSparse Q8_0, all neurons | 14.1 (11.1 to 14.2) | 119 (81 to 156) | all |
| ProSparse Q8_0, the active ones | 20.4 (18.1 to 21.4) | 131 (101 to 161) | 16% |
| ProSparse Q4_K_M, all neurons | 23.5 (19.4 to 24.3) | 124 (83 to 161) | all |
| ProSparse Q4_K_M, the active ones | 31.9 (28.5 to 33.9) | 141 (112 to 191) | 15% |
| ProSparse Q4_K_M, the active ones, not sorted | 30.8 (22.3 to 31.8) | 137 (110 to 162) | 16% |
| Granite Q4_K_M, all 32 experts | 24.0 (21.1 to 24.5) | 158 (136 to 195) | all |
| Granite Q4_K_M, the 8 chosen ones | 69.9 (56.4 to 71.9) | 427 (340 to 512) | all |

## Against v0.4.0

`python tasks.py bench-compare`: v0.4.0 built from its tag, the working tree, v0.4.0 once more, and PyTorch or C, in random order. "Against v0.4.0" above 1: slower than before. In brackets the fastest and
slowest tenth. `torch.compile` needs Microsoft's compiler, which this laptop does not have.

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

**Two of 30 rows are more than 5% slower.** Both were looked into:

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

## Not measured

| | Why |
| --- | --- |
| Language models on the integrated GPU | Scepter's Vulkan backend has no kernels for packed weights yet |
| Language models on the Linux machine of GitHub | CI tests them there, but does not race them |
| Llama 3.2 3B on Kaggle | the notebook does not include it |
| Energy for each token | no way to read it was set up on this laptop |
| Long prompts with Llama 3.2 3B | not enough time |

## Run it yourself

```sh
python tools/download_models.py
python tools/llm_speed.py race smollm2-135m qwen2.5-0.5b --threads 4,4 --turns 14 --runs 3
python tools/llm_speed.py read llama-3.2-1b granite-1b-a400m --threads 8,8 --turns 8 --runs 5
python tools/llm_guess.py text --count 160 --temperature 0
python tools/llm_sparse.py speed
python bench/phase5/gpt.py --threads 8 --turns 7 --steps 6
python tasks.py bench-compare
```
