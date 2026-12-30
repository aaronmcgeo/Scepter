# Speed of language models

Intel i3-1215U (2 fast and 4 slow cores, 8 threads, AVX2 and AVX-VNNI), 8 GB of DDR4-3200 in one module, Windows 11, mains power. Measured in the
night from 2026-12-26 to 2026-12-27 where a heading does not say something else, before the release. All results of that night, also against v0.4.0, are in
[RESULTS-phase5.md](../../bench/RESULTS-phase5.md). The newer ones, of version 0.6, are in [RESULTS-phase6.md](../../bench/RESULTS-phase6.md). llama.cpp is version b13683 (commit d5805a3), in two builds:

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

At least 40 timed runs for each number, after a warm-up; the median and the range. The engines take turns in random order, each as a program of its own. All
of them compute what follows the last token of a prompt, and nothing for the others (llama.cpp: `output = i == n_tokens - 1` in
`common_batch_get_one`). llama-bench makes up its tokens, which takes the same work. The tool waits while the laptop runs on battery, and shows the clock of the
processor.

## Limits

`bench/llm/limits.c` measures what the machine can do: it reads 21 to 22 GB/s from memory and computes about 455 GFLOP/s
with f32 (8 threads; 350 with 4).

- **Writing** a token reads all weights once, so the memory limits it. GB/s counts the bytes of the matrices and nothing else.
- **Reading** a prompt uses each weight many times, so the processor limits it. GFLOP/s counts a multiplication and an addition for each
  weight and token. With quantized weights they are done in 8 bits, four times as many in an instruction, so more than 100% of the f32
  peak is possible.

## What it says

- **Writing: 1 to 10% faster** than the better build of llama.cpp in every row. The memory limits both, so more is hardly possible; 1 to 3% is about as much as two runs of
  the same program differ.
- **Reading, Q8_0 and the Q4_K_M files of the small models: 1.9 to 3.7 times as fast**, with 4 and with 8 threads, also with long prompts. The Q4_K_M files of small models are mostly
  Q5_0 and Q8_0, because their rows are not made of 256 numbers.
- **Reading, real 4-bit files: 5% faster (1B) and 37% (3B) with 4 threads, 20 to 30% (1B) with 8.** For Q4_0 and Q4_K llama.cpp rearranges the weights for AVX2 when it opens a
  file (`ggml_repack_get_optimal_repack_type`), for Q8_0 and Q5_0 it does not. With Q4_0 Scepter is 57% faster.
- **Reading, bf16:** 3% (Qwen2.5) and 23% (SmolLM2) faster.
- **Less memory** than llama.cpp in every row; for the 1B model 864 MB instead of 1,359.
- The native build of llama.cpp is not faster than the official one, which has kernels for this processor too. It stops with an error
  on the Q4_0 file, so only the official one is shown there.
- On a Xeon without VNNI Scepter wrote 2 to 14% and read 25 to 67% faster in two runs ([Kaggle](../../bench/phase5/kaggle-2bf6ea4.md), 2026-12-27). The day before, with older code, writing SmolLM2 Q4_K_M was 6% **slower**
  there ([that run](../../bench/phase5/kaggle-4d89dc7.md)).

Models of which only a part is computed, a mixture of experts among them, have their own page with their speeds: [sparse.md](sparse.md).

## Writing, and reading 38 tokens, with 4 threads

The percentages are parts of the limits measured in the same race (20.9 to 21.9 GB/s, 453 to 457 GFLOP/s).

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

## Prompts of 38, 512 and 2,048 tokens, with 8 threads

Tokens per second, and the part of the f32 peak (456 GFLOP/s).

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

## Other processors

The same laptop with the kernels for others ([tuning.md](../tuning.md)), on 2026-12-25: a `--portable` program with `SCEPTER_CPU`, 4 threads, a prompt of 128
tokens, the median of 15 runs. An older processor is slower than this in other ways too, so these numbers only compare the kernels.

| Reading / writing, tokens/s | plain | sse4.2 | avx2 | avx2-vnni |
| --- | --- | --- | --- | --- |
| SmolLM2-135M, Q8_0 | 357 / 44.1 | 619 / 112 | 810 / 123 | 1485 / 126 |
| Qwen2.5-0.5B, Q4_K_M | 99.9 / 5.1 | 193 / 36.3 | 259 / 43.3 | 441 / 43.7 |
| Llama-3.2-1B, Q4_K_M | 37.2 / 2.4 | 69.1 / 20.1 | 118 / 24.7 | 191 / 25.5 |

With AVX2 but without VNNI, reading is now 2.0 to 2.8 times as fast as with the kernels of the day before (843 against 410, 260 against 93, 114
against 57 tokens per second).

## Long prompts with 4 threads

On 2026-12-24, before the last changes to the kernels, 15 timed runs each. Tokens per second, and the part of the f32 peak:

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

Measured on 2026-12-24, the median of 9 runs, tokens per second (llama.cpp: the official build):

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

PyTorch 2.16 with `transformers` 5.27, 4 threads, in the same race. "int8" is its dynamic quantization of all linear layers. First the two formats of Scepter that are nearest:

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
