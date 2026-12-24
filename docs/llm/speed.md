# Speed of language models

A first measurement from Phase 5, before the release (2026-12-24): Intel i3-1215U (2 fast and 4 slow cores, 8 threads), 8 GB of DDR4-3200
in one module, Windows 11, mains power. PyTorch 2.16 with `transformers` 5.27; llama.cpp b13683, its official build for Windows, which
picks its kernels for Alder Lake.

```sh
python tools/llm_bf16_gguf.py smollm2-135m qwen2.5-0.5b   # the same bf16 weights for llama.cpp
python tools/llm_speed.py tune                            # the best number of threads
python tools/llm_speed.py race                            # everybody with 4 threads
```

15 timed runs for each number, after a warm-up. The engines take turns in random order, each as a program of its own. Shown are the median
and the range. Scepter and PyTorch read the same 38 tokens; llama-bench makes up its own, which takes the same work.

## Limits

`bench/llm/limits.c` measures what the machine can do with any number of threads: it reads **22.4 GB/s** from memory and computes
**455 GFLOP/s** with f32.

- **Writing** a token reads all weights once, so the memory limits it. GB/s counts the bytes of the matrices and nothing else.
- **Reading** a prompt uses each weight many times, so the processor limits it. GFLOP/s counts a multiplication and an addition for
  each weight and token, and nothing else.

## 4 threads for everybody

| Model | Engine | Writing, tokens/s | GB/s | of the memory | Reading, tokens/s | GFLOP/s | of the peak |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, bf16 | 67.6 (56.5 to 70.5) | 18.2 | 81% | 616 (536 to 702) | 132 | 29% |
| | llama.cpp, bf16 | 70.0 (67.8 to 72.6) | 18.8 | 84% | 693 (614 to 716) | 148 | 33% |
| | Scepter, Q8_0 | 47.0 (41.2 to 52.3) | 6.7 | 30% | 464 (374 to 549) | 99 | 22% |
| | llama.cpp, Q8_0 | 126 (100 to 135) | 18.0 | 80% | 531 (518 to 561) | 114 | 25% |
| | PyTorch, f32 | 19.5 (16.4 to 20.3) | 10.5 | 47% | 361 (295 to 404) | 77 | 17% |
| | PyTorch, bf16 | 23.5 (17.3 to 25.5) | 6.3 | 28% | 76.7 (67.8 to 78.1) | 16 | 4% |
| Qwen2.5-0.5B | Scepter, bf16 | 19.5 (10.5 to 20.4) | 19.3 | 86% | 177 (82 to 225) | 128 | 28% |
| | llama.cpp, bf16 | 18.2 (13.3 to 20.3) | 18.0 | 80% | 219 (183 to 231) | 158 | 35% |
| | PyTorch, f32 | 6.5 (3.2 to 7.4) | 12.9 | 58% | 122 (42 to 135) | 88 | 19% |
| | PyTorch, bf16 | 10.0 (5.4 to 10.9) | 9.9 | 44% | 26.0 (17.0 to 26.2) | 19 | 4% |

## The best number of threads

Tokens per second, the median of 15 runs; writing 40 steps.

| Model | Engine | | 1 | 2 | 3 | 4 | 5 | 6 | 8 | Best |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | Scepter, bf16 | reading | 391 | 466 | 534 | 620 | 637 | 745 | 699 | **6** |
| | Scepter, bf16 | writing | 56.1 | 68.5 | 70.4 | 70.9 | 70.3 | 70.8 | 60.8 | **4** |
| | llama.cpp, bf16 | reading | 304 | 482 | 576 | 683 | 736 | 787 | 896 | **8** |
| | llama.cpp, bf16 | writing | 47.6 | 67.6 | 68.7 | 70.7 | 71.4 | 71.0 | 65.9 | **5** |
| Qwen2.5-0.5B | Scepter, bf16 | reading | 105 | 159 | 177 | 168 | 217 | 238 | 232 | **6** |
| | Scepter, bf16 | writing | 15.1 | 18.9 | 19.6 | 19.5 | 19.3 | 18.2 | 16.5 | **3** |
| | llama.cpp, bf16 | reading | 90 | 158 | 193 | 220 | 240 | 252 | 288 | **8** |
| | llama.cpp, bf16 | writing | 12.8 | 18.5 | 19.1 | 19.7 | 19.8 | 18.2 | 17.1 | **5** |

## What it says

- Writing with bf16: Scepter and llama.cpp are equal within the noise, at 80 to 86% of the memory.
- Reading with bf16: llama.cpp is ahead by 12 and 24% with 4 threads, and by about 20% when both use their best number.
- Writing with 8 bits: llama.cpp is 2.7 times as fast. It multiplies whole numbers of 8 bits; Scepter still turns every weight into
  f32 first, with plain code.
