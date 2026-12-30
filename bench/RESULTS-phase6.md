# Phase 6 benchmarks (v0.6.0)

Measured on 2026-12-29 on one laptop: Intel i3-1215U (2 fast and 4 slow cores, 8 threads, AVX2 and AVX-VNNI, no AVX-512), 8 GB of DDR4-3200 in one module,
Windows 11, mains power.

- **Taking turns.** All engines of a table run in random order, each as a program of its own, after a warm-up. Language models: medians of 42 timed runs (long prompts: 20), with the slowest and the fastest one in brackets.
- **The same files.** Scepter and llama.cpp read the same GGUF file, with the same number of threads and the same length of prompt and answer. llama.cpp is b13683 (d5805a3), in two builds: "native" was built here
  with gcc 15.2 and `-march=native`, "official" is the release for Windows. The native one crashes on this laptop with the Q4_0 file, so only the official one is shown there.
- **PyTorch** 2.16.0+cpu, language models with `transformers`; "int8" is its dynamic quantization of all linear layers.
- **No guesses in the normal rows** (`tests/llm/speed.scep` never turns them on). Guessing did not change in this version; its table is in [RESULTS-phase5.md](RESULTS-phase5.md).
- **How quiet it was.** Nobody worked on the laptop, but a virus scanner and an editor were open. At the start of the races other programs used 0.2 (SmolLM2), 0.9 (the three larger models), 1.3 (Qwen2.5) and 1.6 (long
  prompts) of the 8 logical processors. The tools wait while the laptop runs on battery. The column GHz is the clock of the processor during the runs.
- **The language models were raced before the last changes** (5:07 to 8:42 AM): freeing objects, what `scepter tune` finds, and the kernel for products of f32. These tables fix the number of threads, and with bf16 files the old and the new kernel were raced against
  each other afterwards (12 rounds): 0.98 to 1.02, and the old one against itself 0.99 to 1.01, so no clear difference.

## Where Scepter loses

- **Writing with small models in 8-bit and Q4_0 files.** llama.cpp writes 2% (SmolLM2, Q8_0) to 5% (SmolLM2, Q4_0, and Qwen2.5, Q8_0) faster with 4 threads. In phase 5 Scepter was 1 to 3% ahead in these rows. Raced
  against v0.5.0 on the same day, Scepter writes as fast as before with 4 threads; it is llama.cpp that was faster today than then. Both wait for the memory most of the time. (With the 2 threads that Scepter chooses by itself
  it was 2 to 5% faster than with 4 in one race, but llama.cpp was not raced against that.)
- **Small programs without tensors, against C:** 10% slower in the geometric mean, 71% in the worst row (`word_freq`, which looks up words in a dictionary).
- **Products of 256 x 256 numbers with 8 threads:** as fast as PyTorch, not faster.
- **Two kinds of products of matrices on a server processor** (Kaggle's Xeon, AVX2, no AVX-512): 128 x 128, where PyTorch is 14 to 15% faster with 4 threads and 10 to 11% with 2, and 1,024 to 2,048 with 2 threads, 2 to 12%.
  From 256 up, at 4 threads, Scepter matches or slightly beats PyTorch on Kaggle. [All numbers](phase6/kaggle-matmul-rounds.md), and [what was changed](../docs/perf/phase6.md).
- **The graphics of the processor** is slower than its cores with 8 threads, for the small GPT also in the forward pass with 4.
- **Starting:** `scepter run` of a program that was built before takes 112 ms, Python 27 ms.

## Language models in short

4 threads, a prompt of 38 tokens, tokens per second. "llama.cpp" is the better one of its two builds in each column.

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

- **Writing is limited by the memory**, so nobody can be far ahead there: from 4% slower to 9% faster than llama.cpp.
- **Reading is limited by the processor.** There Scepter is ahead in every row, between 8% and 3.8 times as fast.
- **It needs less memory than llama.cpp in every row.**

### Against v0.5.0

Taking turns on the same day, each version with the number of threads that its own `scepter tune` finds (for writing 2 now, 4 before; for reading 8):

| | Writing | Reading | Rounds |
| --- | --- | --- | --- |
| SmolLM2-135M, Q8_0 | **1.00x** (119.3 against 118 tokens/s) | 0.99x (2072 against 2087 tokens/s) | 40 |
| Qwen2.5-0.5B, Q4_K_M | **0.99x** (42 against 42.5 tokens/s) | 0.98x (701.7 against 714 tokens/s) | 40 |
| Llama-3.2-1B, Q4_K_M | **1.04x** (23.1 against 22.3 tokens/s) | 0.91x (262.6 against 288 tokens/s) | 20 |

**Reading with Llama 3.2 1B** came out 10% slower in this race. The same programs were raced again, 16 rounds with longer pauses: 1.02x (0.998 to 1.037) right after writing, 0.99x alone. Why it was slower the first time is not known. Two races before this one gave 1.03x, 1.07x and 1.03x, and 1.00x, 1.03x and 1.07x
for writing. So writing is as fast as before or a little faster, with half of the threads.

Medians of the ratio in the same round, so they can differ a little from the ratio of the two medians in brackets. v0.5.0 against itself in the same races: 0.99 to 1.02.

With 4 threads for everything, as in the tables below, writing is equal, and reading was 1.24x as fast (SmolLM2, Q8_0, 12 rounds with pauses). How much depends on where the system puts the threads: in the night of phase 5
v0.5.0 read as fast as this version does now.

Why: [docs/perf/phase6.md](../docs/perf/phase6.md).

### Writing and reading, 4 threads

Limits measured in the same races: 22.2 to 22.8 GB/s and 453 to 456 GFLOP/s.

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak | First token, ms | Memory, MB | GHz |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q4_K_M | 166 (145 to 179) | 17.2 | 75% | 1725 (1126 to 1757) | 369 | 81% | 22 | 132 | 4.2 (1.9 to 4.4) |
|  | llama.cpp, native, Q4_K_M | 166 (151 to 171) | 17.2 | 75% | 449 (442 to 454) | 96 | 21% | 85 | 151 | 4.2 (1.7 to 4.4) |
|  | llama.cpp, official, Q4_K_M | 164 (158 to 167) | 16.9 | 74% | 460 (453 to 498) | 98 | 22% | 83 | 157 | 4.0 (1.9 to 4.4) |
|  | Scepter, Q8_0 | 133 (117 to 136) | 19.1 | 84% | 1744 (874 to 1790) | 373 | 82% | 22 | 171 | 4.0 (1.9 to 4.4) |
|  | llama.cpp, native, Q8_0 | 136 (134 to 139) | 19.4 | 85% | 519 (510 to 527) | 111 | 24% | 73 | 181 | 4.2 (1.9 to 4.4) |
|  | llama.cpp, official, Q8_0 | 135 (131 to 136) | 19.2 | 84% | 538 (524 to 615) | 115 | 25% | 71 | 187 | 4.0 (1.9 to 4.4) |
|  | Scepter, Q4_0 | 193 (187 to 200) | 17.4 | 76% | 1799 (1444 to 1855) | 385 | 85% | 21 | 118 | 4.2 (1.9 to 4.4) |
|  | llama.cpp, official, Q4_0 | 202 (185 to 207) | 18.2 | 80% | 1196 (1014 to 1277) | 256 | 56% | 32 | 192 | 4.0 (1.9 to 4.4) |
|  | Scepter, bf16 | 75.3 (70.1 to 77.8) | 20.3 | 89% | 878 (675 to 892) | 188 | 41% | 43 | 294 | 3.8 (1.7 to 4.1) |
|  | llama.cpp, native, bf16 | 75.2 (64.1 to 76.2) | 20.2 | 89% | 702 (607 to 720) | 150 | 33% | 54 | 307 | 3.5 (1.6 to 4.0) |
|  | llama.cpp, official, bf16 | 73.7 (63.5 to 75.1) | 19.8 | 87% | 678 (620 to 713) | 145 | 32% | 56 | 313 | 3.5 (1.6 to 4.0) |
| Qwen2.5-0.5B | Scepter, Q4_K_M | 45.2 (43.6 to 47.8) | 17.7 | 80% | 515 (426 to 589) | 372 | 82% | 74 | 444 | 3.6 (1.6 to 3.9) |
|  | llama.cpp, native, Q4_K_M | 44.0 (39.5 to 48.9) | 17.2 | 78% | 146 (101 to 147) | 105 | 23% | 261 | 493 | 3.5 (1.5 to 3.6) |
|  | llama.cpp, official, Q4_K_M | 44.8 (33.3 to 48.5) | 17.6 | 79% | 149 (117 to 151) | 108 | 24% | 254 | 510 | 3.4 (1.5 to 3.5) |
|  | Scepter, Q8_0 | 37.5 (34.2 to 39.0) | 19.7 | 89% | 470 (363 to 594) | 340 | 75% | 81 | 578 | 3.8 (1.8 to 3.9) |
|  | llama.cpp, native, Q8_0 | 39.2 (34.5 to 40.3) | 20.6 | 93% | 164 (143 to 187) | 119 | 26% | 231 | 596 | 3.7 (1.6 to 3.7) |
|  | llama.cpp, official, Q8_0 | 39.1 (29.7 to 39.9) | 20.5 | 92% | 171 (141 to 177) | 124 | 27% | 222 | 612 | 3.5 (1.6 to 3.6) |
|  | Scepter, bf16 | 21.1 (19.3 to 21.6) | 20.9 | 94% | 240 (182 to 254) | 174 | 38% | 158 | 1032 | 4.0 (1.7 to 4.3) |
|  | llama.cpp, native, bf16 | 21.1 (19.8 to 21.4) | 20.9 | 94% | 223 (181 to 233) | 161 | 35% | 170 | 1057 | 3.9 (3.6 to 4.0) |
|  | llama.cpp, official, bf16 | 20.7 (19.8 to 21.0) | 20.5 | 92% | 222 (173 to 232) | 161 | 35% | 171 | 1074 | 3.6 (1.6 to 3.7) |
| Llama-3.2-1B | Scepter, Q4_K_M | 25.3 (22.6 to 25.7) | 20.2 | 90% | 215 (164 to 226) | 421 | 93% | 177 | 864 | 3.9 (3.7 to 4.1) |
|  | llama.cpp, native, Q4_K_M | 22.2 (20.7 to 23.9) | 17.8 | 79% | 184 (165 to 189) | 361 | 80% | 206 | 1359 | 3.9 (1.7 to 3.9) |
|  | llama.cpp, official, Q4_K_M | 23.4 (20.9 to 24.7) | 18.7 | 83% | 199 (98 to 202) | 389 | 86% | 191 | 1385 | 3.6 (1.6 to 4.0) |
| Granite-3.1-1B-A400M | Scepter, Q4_K_M | 68.9 (57.0 to 73.4) | 18.7 | 83% | 406 (301 to 460) | 308 | 68% | 94 | 860 | 3.9 (1.7 to 4.0) |
|  | llama.cpp, native, Q4_K_M | 61.0 (52.0 to 69.2) | 16.6 | 74% | 176 (157 to 178) | 133 | 29% | 216 | 1470 | 3.8 (1.7 to 3.8) |
|  | llama.cpp, official, Q4_K_M | 63.2 (54.1 to 68.1) | 17.1 | 76% | 189 (162 to 197) | 144 | 32% | 201 | 1475 | 3.6 (1.6 to 3.8) |
| Llama-3.2-3B | Scepter, Q4_K_M | 10.1 (8.3 to 10.3) | 20.4 | 91% | 76.7 (57.0 to 79.2) | 434 | 96% | 495 | 2102 | 4.0 (1.9 to 4.3) |
|  | llama.cpp, native, Q4_K_M | 8.9 (8.0 to 9.3) | 17.9 | 80% | 40.5 (28.6 to 53.0) | 229 | 51% | 937 | 3492 | 4.0 (1.8 to 4.2) |
|  | llama.cpp, official, Q4_K_M | 9.5 (8.5 to 9.9) | 19.0 | 84% | 43.9 (21.8 to 71.4) | 248 | 55% | 866 | 3518 | 4.0 (1.8 to 4.1) |

### Long prompts, 8 threads

Tokens per second, and the part of the peak for f32 (453 GFLOP/s). Weights of 8 bits are multiplied four times as many at once, so more than 100% is possible.

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q4_K_M | 2110 (1985 to 2183), 100% | 1630 (1353 to 2032), 76% | 889 (761 to 907), 42% |
|  | llama.cpp, native, Q4_K_M | 715 (445 to 796), 34% | 521 (424 to 753), 24% | 422 (382 to 441), 20% |
|  | llama.cpp, official, Q4_K_M | 810 (706 to 817), 38% | 551 (523 to 582), 26% | 450 (446 to 458), 21% |
| Qwen2.5-0.5B | Scepter, Q4_K_M | 732 (706 to 746), 117% | 560 (545 to 589), 89% | 436 (425 to 440), 69% |
|  | llama.cpp, native, Q4_K_M | 237 (150 to 258), 38% | 182 (159 to 186), 29% | 170 (165 to 171), 27% |
|  | llama.cpp, official, Q4_K_M | 227 (147 to 265), 36% | 194 (187 to 195), 31% | 178 (164 to 179), 28% |
| Llama-3.2-1B | Scepter, Q4_K_M | 296 (218 to 307), 128% | 231 (230 to 233), 99% | 201 (192 to 202), 86% |
|  | llama.cpp, native, Q4_K_M | 172 (87 to 240), 75% | 182 (173 to 184), 78% | 161 (159 to 163), 69% |
|  | llama.cpp, official, Q4_K_M | 229 (175 to 257), 99% | 193 (185 to 197), 83% | 170 (167 to 171), 73% |
| Granite-3.1-1B-A400M | Scepter, Q4_K_M | 520 (469 to 542), 87% | 463 (383 to 516), 77% | 376 (348 to 382), 63% |
|  | llama.cpp, native, Q4_K_M | 267 (44 to 304), 45% | 213 (200 to 218), 36% | 191 (185 to 193), 32% |
|  | llama.cpp, official, Q4_K_M | 282 (202 to 319), 47% | 232 (210 to 235), 39% | 205 (191 to 206), 34% |

### Against PyTorch, 4 threads

| Model | | Writing, tokens/s | Reading, tokens/s | First token, ms | Memory, MB |
| --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | 133 (117 to 136) | 1744 (874 to 1790) | 22 | 171 |
| SmolLM2-135M | Scepter, bf16 | 75.3 (70.1 to 77.8) | 878 (675 to 892) | 43 | 294 |
| SmolLM2-135M | PyTorch, f32 | 20.5 (19.6 to 22.0) | 355 (317 to 414) | 107 | 901 |
| SmolLM2-135M | PyTorch, bf16 | 22.5 (21.1 to 23.5) | 66.6 (63.3 to 78.9) | 570 | 621 |
| SmolLM2-135M | PyTorch, int8 | 25.9 (24.6 to 27.6) | 386 (355 to 470) | 99 | 1761 |
| Qwen2.5-0.5B | Scepter, Q8_0 | 37.5 (34.2 to 39.0) | 470 (363 to 594) | 81 | 578 |
| Qwen2.5-0.5B | Scepter, bf16 | 21.1 (19.3 to 21.6) | 240 (182 to 254) | 158 | 1032 |
| Qwen2.5-0.5B | PyTorch, f32 | 7.6 (7.2 to 7.7) | 125 (104 to 133) | 303 | 2325 |
| Qwen2.5-0.5B | PyTorch, bf16 | 10.5 (10.2 to 10.7) | 23.8 (22.2 to 24.6) | 1595 | 1350 |
| Qwen2.5-0.5B | PyTorch, int8 | 16.8 (14.3 to 17.3) | 173 (139 to 228) | 220 | 3962 |

### Chats without an end

SmolLM2-135M, Q8_0, room for 2,048 tokens, 50,176 tokens in a row: 322 MB when the oldest part went for the first time, 323 MB at the end. The perplexity of a text of 7,168 tokens is 2% higher than with room for
all of it. The table for other sizes is in [docs/llm/endless.md](../docs/llm/endless.md).

## Python

A module that was built with `scepter build --python-module`. Medians of 15 runs, 5 of what takes longer than half a second. The other tables are in [phase6/python-modules.md](phase6/python-modules.md).

| | Python | NumPy | Scepter, the same loops | Scepter, `par for` or tensors |
| --- | --- | --- | --- | --- |
| Mandelbrot set, 300 x 200 points | 165.2 ms | 24.5 ms | 8.0 ms (21x) | 5.3 ms (31x) |
| distances between 300 points | 61.5 ms | 1.2 ms | 7.8 ms (8x) | 0.4 ms (164x) |

A call costs 46 ns, one with two numbers 81 ns; a function of Python with two numbers 24 ns. On one fast core, taking turns with the state before this phase's last milestones: 38 ns instead of 169, and 69 instead of 213.

## Starting

`python bench/phase6/start_times.py`, medians of 15:

| | median | from, to |
| --- | --- | --- |
| `scepter run`, nothing in the cache | 2.23 s | 2.00 s to 10.71 s |
| `scepter run`, after a change | 515 ms | 491 ms to 958 ms |
| `scepter run`, again | 112 ms | 103 ms to 172 ms |
| `python hello.py` | 27 ms | 24 ms to 67 ms |

Building one of the 17 examples takes 435 ms, with `--release` 764 ms (medians).

Installing the release package in a new home folder, on the machines of the CI (run 52273876249), one run each. The C compiler was downloaded before, so this is without the time of the download:

| | Installing | The first program | The same again |
| --- | --- | --- | --- |
| Linux, x64 | 4.2 s | 3.0 s | 0.0 s |
| Linux, ARM | 4.0 s | 4.4 s | 0.0 s |
| Windows, x64 | 15.6 s | 3.9 s | 0.1 s |
| macOS, ARM | 10.5 s | 4.9 s | 0.2 s |
| macOS, Intel | 20.5 s | 10.3 s | 0.3 s |

## The GPT of phase 4: training and forward pass

Milliseconds for a step (42 timed ones). `bench/phase5/gpt.py`. 8 threads:

| GPT | | Scepter, CPU | Scepter, GPU (Vulkan) | PyTorch, CPU | CPU, against PyTorch |
| --- | --- | --- | --- | --- | --- |
| 1.8M | training step | 108 (106 to 137) | 177 (173 to 194) | 175 (153 to 223) | **1.62x** |
| 1.8M | forward pass | 29 (29 to 33) | 64 (62 to 68) | 50 (47 to 60) | **1.70x** |
| 25M | training step | 399 (382 to 439) | 450 (443 to 466) | 567 (506 to 681) | **1.42x** |
| 25M | forward pass | 104 (100 to 111) | 142 (141 to 149) | 124 (121 to 142) | **1.20x** |

4 threads:

| GPT | | Scepter, CPU | Scepter, GPU (Vulkan) | PyTorch, CPU | CPU, against PyTorch |
| --- | --- | --- | --- | --- | --- |
| 1.8M | training step | 179 (160 to 200) | 177 (172 to 190) | 267 (257 to 292) | **1.49x** |
| 1.8M | forward pass | 52 (46 to 71) | 63 (62 to 67) | 83 (77 to 87) | **1.59x** |
| 25M | training step | 615 (568 to 677) | 451 (443 to 461) | 830 (807 to 862) | **1.35x** |
| 25M | forward pass | 181 (158 to 213) | 142 (140 to 151) | 217 (210 to 221) | **1.20x** |

## Against v0.5.0, PyTorch and C

`python tasks.py bench-compare`: v0.5.0 built from its tag, the working tree, v0.5.0 once more, and PyTorch or C, in random order. "Against v0.5.0" above 1: slower than before. In brackets the fastest and
slowest tenth. `torch.compile` needs Microsoft's compiler, which this laptop does not have.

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

**Three of 30 rows failed:** more than 5% slower, and by more than v0.5.0 differs from itself. Those, and `mlp_train` with 6 threads (1.09, v0.5.0 against itself 1.04), were raced once more, in the same round against v0.5.0, which ran twice (80 rounds, the small network 50):

| | Now against v0.5.0 (95% range) | v0.5.0 against itself | Single rounds, middle half |
| --- | --- | --- | --- |
| `matmul2d` | 1.00 (0.95 to 1.05) | 1.03 (1.00 to 1.11) | 0.89 to 1.14 |
| **`fannkuch`** | **1.09 (1.07 to 1.11)** | 1.00 (0.98 to 1.01) | 1.04 to 1.14 |
| `mlp_infer`, 6 threads | 0.96 (0.93 to 0.99) | 1.03 (0.99 to 1.11) | 0.92 to 1.01 |
| `mlp_train`, 6 threads | 0.98 (0.95 to 1.04) | 1.01 (0.98 to 1.07) | 0.93 to 1.08 |

**`fannkuch` is really slower, and the reason is where its code stands in memory.** The compiler gives LLVM the same code, apart from a note that the main function is not to be put into another one; but the runtime around it is longer. The same function, byte for byte, moved by 0, 16, 32 and 48 bytes takes 1.05, 1.00, 1.11 and 1.01 times as long as v0.5.0
(40 rounds). In a release build it stands at one of the slow places. Why the processor minds is not known. [KNOWN_ISSUES.md](../KNOWN_ISSUES.md)

## Not measured

| | Why |
| --- | --- |
| AVX-512 | no computer with it, and Kaggle's machine does not have it either; the kernels are tested on an emulator and on a machine of the CI, but nobody knows how fast they are |
| Threads on cores of their own on Linux | no Linux computer with two kinds of cores |
| Long prompts with Llama 3.2 3B, and all formats of the larger models | not enough time |
| How long the downloads of an installation take | that depends on the line |
| Energy for each token | no way to read it was set up on this laptop |

## Run it yourself

```sh
python tools/download_models.py
python tools/llm_speed.py race smollm2-135m qwen2.5-0.5b --threads 4,4 --turns 14 --runs 3
python tools/llm_speed.py read llama-3.2-1b granite-1b-a400m --threads 8,8 --turns 4 --runs 5
python bench/phase5/gpt.py --threads 8 --turns 7 --steps 6
python bench/phase6/python_modules.py
python bench/phase6/start_times.py
python tasks.py bench-compare
```
