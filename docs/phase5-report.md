# Phase 5 report

Goal: run real language models on everyday hardware, faster than PyTorch and at least as fast as llama.cpp, with numbers that anybody can check. Release v0.5.0.

**The headline: Llama 3.2 1B (4 bits) chats on an i3 laptop with 8 GB of RAM.** It writes 25.2 tokens per second, reads a prompt at 208, says its first word after 0.18 s and needs 864 MB
(4 threads, 38 tokens, [bench/RESULTS-phase5.md](../bench/RESULTS-phase5.md)). llama.cpp with the same file: 24.3, 198, 0.19 s and 1,359 MB.

## Exit criteria

| Criterion | State |
| --- | --- |
| Gate: v0.4.0 released, CI green, audit | ✅ |
| Source files end in `.scep`; `.sct` still works, with the warning E0309 | ✅ |
| New logo, and an icon for `.scep` files | ✅ in the Windows Explorer it is an opt-in command of the extension |
| GGUF and safetensors through memory mapping; damaged files give errors | ✅ 1,000 damaged files in every full check |
| The tokens of the reference tokenizers | ✅ 5,000 texts for each family and every character of Unicode |
| The logits and the text of the reference | ✅ 50 of 50 prompts for SmolLM2, Qwen2.5 and Granite, logits at most 0.0004 apart. ProSparse: 50 of 50, but logits up to 0.8 apart, because the model has a hard border ([sparse.md](llm/sparse.md)) |
| Quantized kernels; perplexity within 1% of llama.cpp's | ✅ within 0.1% for three models |
| Chat with streaming, a cache, all options and templates | ✅ `examples/llm/chat.scep` |
| A 1B model with 4 bits in 8 GB | ✅ and a 3B model: 10.0 tokens per second, 2.1 GB |
| Kernels chosen for the processor, tuning, sharing of work, guesses, early exit, silent neurons, experts | ✅ each with its speedup below. **Early exit brings nothing worth having** with the models tried |
| Profiles and a search for kernels | ✅ the tokenizer became 9% faster; a kernel 9% faster was found on the i3, and one 4% faster on a Xeon, with which a GPT runs 3 to 5% faster |
| Benchmarks against PyTorch and llama.cpp | ✅ with gaps, see "Not done" |
| `bench-compare` without a row that is more than 5% slower | ❌ **2 of 30 rows failed**, both looked into, see below |
| `python tasks.py check` and CI green | ✅ 10 of 10 jobs |
| Documentation | ✅ |

## What was built

- **Model files** ([files.md](llm/files.md)): GGUF, safetensors and configurations, mapped and never copied; `scepter model-info`; the item type `packed` for nine storage formats.
- **Tokenizer** ([tokenizer.md](tokenizer.md)): byte-level BPE in Scepter, 6 to 15 times as fast as Hugging Face's on one thread; chat templates.
- **`orb.llm`** ([README](llm/README.md)): Llama, SmolLM2, Qwen2, Granite with experts, MiniCPM; sessions, sampling, a chat.
- **Kernels** ([quantization.md](quantization.md), [tuning.md](tuning.md)): products in whole numbers of 8 bits for x86-64 in five levels and ARM in two; `--portable`; `scepter tune`.
- **Less work for the same text** ([speculative.md](llm/speculative.md), [sparse.md](llm/sparse.md)): guesses by a small model or from the text itself, silent neurons, experts.
- **Profiles** ([profiles.md](profiles.md)), **`scepter tune --evolve matmul`**, one build cache for the user.
- **Tools:** `tools/llm_speed.py` races engines in random order, waits while the laptop runs on battery and shows the clock of the processor.

## Speed

Tokens per second, 4 threads, the median of at least 40 runs, against the better build of llama.cpp:

| Model | Writing: Scepter | llama.cpp | Reading: Scepter | llama.cpp | Memory, MB: Scepter | llama.cpp |
| --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 135M, Q8_0 | 134 | 131 | 1730 | 535 | 171 | 182 |
| Qwen2.5 0.5B, Q4_K_M | 48.3 | 46.4 | 465 | 149 | 444 | 493 |
| Llama 3.2 1B, Q4_K_M | 25.2 | 24.3 | 208 | 198 | 864 | 1359 |
| Granite 3.1 1B with experts, Q4_K_M | 70.6 | 64.2 | 386 | 189 | 861 | 1470 |
| Llama 3.2 3B, Q4_K_M | 10.0 | 9.5 | 74.5 | 54.3 | 2102 | 3492 |

- **llama.cpp:** ahead in all 10 rows of model and format. Writing is limited by the memory, so leads of 1 to 3% there are practically a tie.
- **PyTorch:** Qwen2.5 0.5B with 8 bits writes 38.4 against 18.4 tokens per second. Training a small GPT is 1.3 to 1.8 times as fast on the laptop, and 1.5 times on GitHub's Linux
  machine, also against `torch.compile`. On Kaggle's Xeon it is 1.2 times. **Behind PyTorch there:** single products of matrices, by 5 to 20%, and using a small network, by 4%.
- **Guesses from the text:** 1.05 to 2.24 times as fast in 24 of 24 rows, with the same text. Never part of the other tables.
- **On a Xeon without VNNI** ([Kaggle](../bench/phase5/kaggle-2bf6ea4.md)): writing 2 to 14% and reading 25 to 67% ahead of llama.cpp, in two runs. Guesses from the text are no longer slower there in a chat (1.00 instead of 0.96).
  That processor has AVX2 and FMA, but **no AVX-512** and no VNNI, so Scepter used its `avx2` kernels (the chat says so: "kernels avx2 on Intel(R) Xeon(R) CPU @ 2.20GHz"). These numbers say nothing about the AVX-512 kernels.

### Against v0.4.0

2 of 30 rows were more than 5% slower on the night of the measurement:

- **The product of 512 x 512 matrices on 8 threads, 6%.** The next morning the same program was between 2% faster and 2% slower. 2 to 3% are the price of the new way in which threads share work, which makes GPT
  training faster. Choosing the way by the amount of work was tried; it won this row and lost training, so it was not kept.
- **`fib`, 15%,** and 3 to 7% in 150 more runs. The machine code of the function is the same, byte for byte; only its address changed.

## Tests

| Test | Result |
| --- | --- |
| Compiler, language server and formatter (`cargo test`) | 298 passed |
| Prototype and tools (`pytest`) | 339 passed |
| Programs on both back ends and in release builds | 184 of 184; one of the runs leaves out 12 that need a debug build |
| Operations and a GPT against PyTorch | 476 of 476 and 61 of 61 |
| Model files, tokenizers, kernels, sampling, whole models (`llm-test`) | all passed |
| Kernels of every level with the same settings, sizes and threads (`tune-test`) | all passed; AVX-512 in Intel's emulator and on a Xeon in CI |
| Extension in a real VS Code | 16 of 16 |

## What went wrong in the work itself

- **Six of eight gaps to llama.cpp were not real.** The charger had been unplugged in the middle of the race, and other programs were busy. That is why the tool looks at both now.
- **A test was green with wrong numbers.** They were so wrong that they were not numbers, and `not a number > limit` is false. All comparisons count that as the worst result now.
- **A gain that was none:** holding threads on the fast cores looked 34% faster while another program was busy, and cost 2 to 8% on a quiet laptop. It was taken out again.
- **A wrong explanation:** half of the loss of the 512 x 512 product was first put down to a repair for laptops on battery. A better race did not confirm it, and the text was corrected.

- **Wrong numbers for memory on Linux:** `std.env.peak_memory` also counted the memory of the program that started this one. Kaggle's table showed 713 MB for four different files. Corrected, with a test.

## Not done

| What | Why |
| --- | --- |
| Language models on the GPU | the Vulkan back end has no kernels for packed weights; only the GPT was measured there |
| Energy for each token | no way to read it was set up on the laptop |
| Language models raced on GitHub's Linux machine | CI tests them there, but does not race them; the GPT is raced |
| Llama 3.2 3B on Kaggle | the notebook does not include it |
| The speed of the AVX-512 kernels | they are tested, but no machine with AVX-512 was measured; Kaggle's Xeon has none |
| A text of 10,000 tokens without leaks | tested with a conversation of 2,400 written tokens in a context of 700, and with 2,000 in a row |
| Weights rearranged for the kernels | writing is at the limit of the memory; reading would gain up to a quarter, for a second copy of the model |
| A whole model of the Llama 2 kind | its kind of tokenizer (SentencePiece) is tested with a vocabulary made for the tests and with MiniCPM |

## For Phase 6

- **Python interop** can use what is here: tensors that show memory of somebody else (the mapped files), and the tokenizers that were compared with Python's.
- **The largest gain left for writing is the memory:** a second module of RAM, or fewer bytes for each token (experts, silent neurons, guesses). Kernels cannot bring much more.
- **Packed weights on the GPU** would make the integrated one useful for reading prompts while the processor does something else.
