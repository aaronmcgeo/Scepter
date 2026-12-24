# Speed of language models

Intel i3-1215U (2 fast and 4 slow cores, 8 threads, AVX2 and AVX-VNNI), 8 GB of DDR4-3200 in one module, Windows 11, mains power. Measured on
2026-12-24, before the release. llama.cpp is version b13683 (commit d5805a3), in two builds:

| | native | official |
| --- | --- | --- |
| Where from | built from source | the release for Windows (CPU, x64) |
| Compiler | gcc 15.2, `-O3 -DNDEBUG -march=native` | Clang 22, the variant for Alder Lake |
| Options | `GGML_NATIVE=ON GGML_OPENMP=OFF BUILD_SHARED_LIBS=OFF`, otherwise the defaults (`GGML_LLAMAFILE`, `GGML_CPU_REPACK` on) | as published, with OpenMP |
| It reports | AVX2, FMA, F16C, BMI2, AVX_VNNI, LLAMAFILE, REPACK | the same, and OPENMP |

With gcc's OpenMP the native build wrote 34 tokens per second instead of 122 (SmolLM2-135M, Q8_0), so it uses llama.cpp's own threads.

```sh
cmake -S llama.cpp -B build-native -G Ninja -DCMAKE_BUILD_TYPE=Release -DGGML_NATIVE=ON -DGGML_OPENMP=OFF \
  -DBUILD_SHARED_LIBS=OFF -DCMAKE_EXE_LINKER_FLAGS=-static \
  -DCMAKE_C_FLAGS=-D_WIN32_WINNT=0x0A00 -DCMAKE_CXX_FLAGS=-D_WIN32_WINNT=0x0A00
python tools/llm_bf16_gguf.py smollm2-135m qwen2.5-0.5b   # the same bf16 weights for llama.cpp
python tools/llm_speed.py race                            # writing, and reading a short prompt
python tools/llm_speed.py read --threads 8,8              # prompts of 38, 512 and 2,048 tokens
```

15 timed runs for each number, after a warm-up; the median and the range. The engines take turns in random order, each as a program of its own. All
of them compute what follows the last token of a prompt, and nothing for the others (llama.cpp: `output = i == n_tokens - 1` in
`common_batch_get_one`). llama-bench makes up its tokens, which takes the same work. During the races other programs, mostly Windows
itself, used between 0.3 and 1.4 of the 8 threads.

## Limits

`bench/llm/limits.c` measures what the machine can do: it read 22.4 GB/s from memory in the morning and 20 to 21 in the evening, and computes
about 455 GFLOP/s with f32 (8 threads; 350 with 4).

- **Writing** a token reads all weights once, so the memory limits it. GB/s counts the bytes of the matrices and nothing else.
- **Reading** a prompt uses each weight many times, so the processor limits it. GFLOP/s counts a multiplication and an addition for each
  weight and token. With quantized weights they are done in 8 bits, four times as many in an instruction, so more than 100% of the f32
  peak is possible.

## What it says

- **Writing: equal.** Scepter is between 6% behind (Q4_0) and 6% ahead (the 1B model), which is about as much as the runs differ. Both
  engines are at 70 to 93% of what the memory delivers.
- **Reading, Q8_0 and the Q4_K_M files of the small models: Scepter is 2.0 to 4.0 times as fast** as the better build of llama.cpp with 4
  threads, and 1.9 to 3.3 times with 8, also with long prompts. The Q4_K_M files of small models are mostly Q5_0 and Q8_0, because
  their rows are not made of 256 numbers.
- **Reading, real 4-bit files: a small lead.** For Q4_0 and Q4_K llama.cpp rearranges the weights for AVX2 when it opens a file
  (`ggml_repack_get_optimal_repack_type`), for Q8_0 and Q5_0 it does not. With the 1B model, whose file is Q4_K and Q6_K, a prompt of 38
  tokens is a tie (Scepter was 6% faster in one race and 18% slower in another), and longer ones are read 8 to 19% faster. With Q4_0
  it is 29%.
- **Reading, bf16:** Scepter is 8 to 12% faster.
- The native build of llama.cpp is not faster than the official one, which has kernels for this processor too. It stops with an error
  on the Q4_0 file, so only the official one is shown there.
- Numbers for SmolLM2 with 4 threads and long prompts vary a lot; its ranges say more than its medians.

## Writing, and reading 38 tokens, with 4 threads

The percentages are parts of the limits measured in the same race (20.2 to 22.5 GB/s, 453 to 455 GFLOP/s).

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | 121 (115 to 128) | 17.4 | 86% | 1662 (1252 to 1721) | 355 | 78% |
| | llama.cpp, native, Q8_0 | 117 (80 to 125) | 16.8 | 83% | 515 (467 to 520) | 110 | 24% |
| | llama.cpp, official, Q8_0 | 117 (104 to 122) | 16.7 | 83% | 528 (493 to 547) | 113 | 25% |
| | Scepter, Q4_K_M | 148 (111 to 161) | 15.4 | 76% | 1577 (745 to 1712) | 337 | 74% |
| | llama.cpp, native, Q4_K_M | 147 (93 to 155) | 15.2 | 75% | 440 (363 to 451) | 94 | 21% |
| | llama.cpp, official, Q4_K_M | 138 (81 to 150) | 14.3 | 71% | 454 (439 to 478) | 97 | 21% |
| | Scepter, bf16 | 68.5 (57.9 to 71.2) | 18.4 | 91% | 753 (689 to 769) | 161 | 35% |
| | llama.cpp, native, bf16 | 64.9 (39.4 to 68.7) | 17.5 | 86% | 674 (435 to 713) | 144 | 32% |
| | llama.cpp, official, bf16 | 66.1 (59.4 to 67.6) | 17.8 | 88% | 663 (603 to 701) | 142 | 31% |
| | Scepter, Q4_0 | 180 (87 to 187) | 16.2 | 72% | 1446 (1141 to 1839) | 309 | 68% |
| | llama.cpp, official, Q4_0 | 191 (121 to 205) | 17.2 | 77% | 1125 (216 to 1168) | 240 | 53% |
| Qwen2.5-0.5B | Scepter, Q8_0 | 35.2 (33.8 to 36.5) | 18.5 | 91% | 502 (418 to 566) | 363 | 80% |
| | llama.cpp, native, Q8_0 | 34.9 (25.6 to 36.6) | 18.3 | 91% | 164 (150 to 173) | 118 | 26% |
| | llama.cpp, official, Q8_0 | 35.2 (33.2 to 35.9) | 18.5 | 92% | 170 (164 to 174) | 123 | 27% |
| | Scepter, Q4_K_M | 45.2 (37.7 to 47.0) | 17.7 | 88% | 498 (392 to 549) | 360 | 79% |
| | llama.cpp, native, Q4_K_M | 44.5 (38.8 to 46.3) | 17.4 | 86% | 144 (121 to 146) | 104 | 23% |
| | llama.cpp, official, Q4_K_M | 43.9 (33.7 to 45.1) | 17.2 | 85% | 147 (134 to 150) | 106 | 23% |
| | Scepter, bf16 | 18.9 (6.4 to 20.1) | 18.7 | 93% | 229 (101 to 261) | 166 | 36% |
| | llama.cpp, native, bf16 | 19.0 (16.0 to 19.6) | 18.8 | 93% | 213 (157 to 223) | 154 | 34% |
| | llama.cpp, official, bf16 | 18.7 (15.4 to 19.4) | 18.4 | 91% | 202 (183 to 226) | 146 | 32% |
| Llama-3.2-1B | Scepter, Q4_K_M | 22.9 (19.7 to 23.4) | 18.3 | 90% | 181 (165 to 216) | 356 | 78% |
| | llama.cpp, native, Q4_K_M | 21.6 (19.4 to 22.2) | 17.3 | 85% | 171 (125 to 176) | 334 | 74% |
| | llama.cpp, official, Q4_K_M | 21.7 (17.9 to 22.0) | 17.4 | 85% | 170 (127 to 192) | 333 | 74% |

## Prompts of 38, 512 and 2,048 tokens

Tokens per second, and the part of the f32 peak (445 to 458 GFLOP/s).

8 threads:

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | 1955 (1439 to 2046), 91% | 1980 (1274 to 2144), 92% | 1018 (916 to 1205), 47% |
| | llama.cpp, native, Q8_0 | 893 (314 to 931), 42% | 681 (353 to 800), 32% | 470 (309 to 494), 22% |
| | llama.cpp, official, Q8_0 | 901 (713 to 970), 42% | 733 (661 to 935), 34% | 542 (413 to 548), 25% |
| | Scepter, Q4_K_M | 2010 (1881 to 2111), 94% | 1963 (1809 to 2132), 91% | 1000 (924 to 1096), 46% |
| | llama.cpp, native, Q4_K_M | 707 (102 to 758), 33% | 544 (505 to 718), 25% | 436 (396 to 443), 20% |
| | llama.cpp, official, Q4_K_M | 797 (632 to 808), 37% | 600 (564 to 736), 28% | 488 (406 to 496), 23% |
| Qwen2.5-0.5B | Scepter, Q8_0 | 642 (464 to 678), 101% | 657 (592 to 783), 103% | 494 (468 to 510), 77% |
| | llama.cpp, native, Q8_0 | 284 (94 to 296), 45% | 217 (155 to 283), 34% | 196 (157 to 200), 31% |
| | llama.cpp, official, Q8_0 | 310 (190 to 318), 49% | 232 (220 to 246), 36% | 210 (158 to 212), 33% |
| | Scepter, Q4_K_M | 676 (521 to 687), 107% | 608 (313 to 688), 95% | 485 (406 to 497), 76% |
| | llama.cpp, native, Q4_K_M | 242 (156 to 250), 38% | 187 (178 to 196), 29% | 175 (133 to 179), 27% |
| | llama.cpp, official, Q4_K_M | 171 (141 to 264), 27% | 206 (198 to 209), 32% | 191 (179 to 192), 30% |
| Llama-3.2-1B | Scepter, Q4_K_M | 272 (196 to 281), 117% | 256 (206 to 260), 110% | 223 (186 to 225), 96% |
| | llama.cpp, native, Q4_K_M | 225 (128 to 240), 97% | 195 (113 to 200), 83% | 172 (162 to 175), 74% |
| | llama.cpp, official, Q4_K_M | 250 (226 to 257), 108% | 216 (181 to 219), 93% | 190 (174 to 191), 82% |

4 threads:

| Model | Engine | 38 tokens | 512 tokens | 2,048 tokens |
| --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | 1240 (908 to 1720), 60% | 1144 (687 to 1739), 55% | 670 (570 to 961), 32% |
| | llama.cpp, native, Q8_0 | 508 (318 to 523), 24% | 425 (355 to 497), 20% | 330 (277 to 355), 16% |
| | llama.cpp, official, Q8_0 | 467 (150 to 541), 22% | 421 (344 to 522), 20% | 339 (246 to 363), 16% |
| | Scepter, Q4_K_M | 962 (366 to 1695), 46% | 1327 (917 to 1659), 63% | 893 (614 to 953), 43% |
| | llama.cpp, native, Q4_K_M | 441 (358 to 451), 21% | 369 (245 to 436), 18% | 305 (270 to 320), 15% |
| | llama.cpp, official, Q4_K_M | 439 (277 to 456), 21% | 423 (281 to 460), 20% | 320 (293 to 330), 15% |
| Qwen2.5-0.5B | Scepter, Q8_0 | 556 (335 to 571), 90% | 622 (453 to 707), 100% | 485 (344 to 490), 78% |
| | llama.cpp, native, Q8_0 | 163 (158 to 166), 27% | 156 (151 to 172), 25% | 142 (125 to 161), 23% |
| | llama.cpp, official, Q8_0 | 170 (120 to 171), 28% | 156 (137 to 160), 25% | 142 (137 to 150), 23% |
| | Scepter, Q4_K_M | 524 (287 to 549), 85% | 591 (420 to 682), 95% | 470 (341 to 474), 76% |
| | llama.cpp, native, Q4_K_M | 144 (111 to 146), 23% | 139 (128 to 147), 22% | 128 (112 to 133), 21% |
| | llama.cpp, official, Q4_K_M | 148 (119 to 153), 24% | 148 (135 to 150), 24% | 134 (126 to 137), 22% |
| Llama-3.2-1B | Scepter, Q4_K_M | 159 (130 to 179), 68% | 195 (174 to 212), 84% | 171 (160 to 177), 73% |
| | llama.cpp, native, Q4_K_M | 184 (131 to 189), 79% | 172 (167 to 183), 73% | 148 (139 to 150), 63% |
| | llama.cpp, official, Q4_K_M | 195 (148 to 200), 84% | 180 (167 to 183), 77% | 156 (142 to 157), 67% |

## The number of threads

An earlier run on the same day, the median of 9 runs, tokens per second (llama.cpp: the official build):

| Model | Engine | | 2 | 3 | 4 | 5 | 6 | 8 | Best |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, Q8_0 | reading | 1281 | 1375 | 1422 | 1429 | 1551 | 1612 | **8** |
| | llama.cpp, Q8_0 | reading | 584 | 451 | 534 | 658 | 758 | 964 | **8** |
| | Scepter, Q8_0 | writing | 122.8 | 122.7 | 120.1 | 117.5 | 116.9 | 114.6 | **2** |
| | llama.cpp, Q8_0 | writing | 115.7 | 121.2 | 122.2 | 125.4 | 121.1 | 112.8 | **5** |
| | Scepter, Q4_K_M | reading | 1304 | 1386 | 1488 | 1527 | 1448 | 1681 | **8** |
| | llama.cpp, Q4_K_M | reading | 523 | 379 | 457 | 551 | 640 | 778 | **8** |
| | Scepter, Q4_K_M | writing | 145.5 | 150.5 | 151.2 | 158.7 | 156.1 | 152.9 | **5** |
| | llama.cpp, Q4_K_M | writing | 141.9 | 151.0 | 148.9 | 148.8 | 154.7 | 152.0 | **6** |
| Qwen2.5-0.5B | Scepter, Q8_0 | reading | 447 | 493 | 540 | 533 | 606 | 597 | **6** |
| | llama.cpp, Q8_0 | reading | 208 | 150 | 170 | 208 | 247 | 309 | **8** |
| | Scepter, Q8_0 | writing | 34.9 | 35.6 | 35.6 | 35.3 | 35.3 | 34.9 | **4** |
| | llama.cpp, Q8_0 | writing | 34.1 | 35.4 | 35.8 | 35.9 | 35.8 | 34.8 | **5** |
| | Scepter, Q4_K_M | reading | 398 | 471 | 530 | 524 | 534 | 569 | **8** |
| | llama.cpp, Q4_K_M | reading | 165 | 132 | 150 | 180 | 204 | 260 | **8** |
| | Scepter, Q4_K_M | writing | 43.4 | 45.3 | 46.1 | 46.3 | 46.5 | 45.0 | **6** |
| | llama.cpp, Q4_K_M | writing | 41.8 | 44.5 | 45.0 | 45.6 | 45.5 | 44.0 | **5** |

## PyTorch

In the morning, with the first version of Scepter's kernels: PyTorch 2.16 with `transformers` 5.27, 4 threads, 15 runs.

| Model | Engine | Writing, tokens/s | Reading 38 tokens, tokens/s |
| --- | --- | --- | --- |
| SmolLM2-135M | f32 | 19.5 (16.4 to 20.3) | 361 (295 to 404) |
| | bf16 | 23.5 (17.3 to 25.5) | 76.7 (67.8 to 78.1) |
| Qwen2.5-0.5B | f32 | 6.5 (3.2 to 7.4) | 122 (42 to 135) |
| | bf16 | 10.0 (5.4 to 10.9) | 26.0 (17.0 to 26.2) |
