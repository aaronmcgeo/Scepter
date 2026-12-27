# The speed pass of 2026-12-26

Where Scepter was behind llama.cpp in the race of that morning, why, and what was done about it. i3-1215U (2 fast and 4 slow cores, AVX2 and AVX-VNNI), 8 GB of DDR4-3200 in one
module, Windows 11, mains power, 4 threads.

**How it was measured.** Each change on its own: the program before, the same program once more as a control, and the program with the change, in random order, 6 to 14 turns
of 3 timed runs each. That is what the numbers here are from. The final numbers, with at least 40 timed runs, are in `bench/RESULTS-phase5.md`. Small differences were looked at in one
program that switches between both ways from token to token, also in random order and with a control. In fixed order, that method once showed 8% where there was nothing.

## The gaps

| Row | In the morning | Clean, before any change | Final race, tokens per second: Scepter against llama.cpp | Closed |
| --- | --- | --- | --- | --- |
| Qwen2.5 0.5B Q4_K_M, writing | 18% behind | 2% ahead | 48.3 against 46.4: **4% ahead** | yes |
| Qwen2.5 0.5B Q8_0, writing | 3% behind | 1% ahead | 38.4 against 37.9: **1% ahead** | yes |
| SmolLM2 Q4_K_M, writing | 4% behind | 10% ahead | 175 against 162: **8% ahead** | yes |
| SmolLM2 Q8_0, writing | 5% behind | 2% ahead | 134 against 131: **2% ahead** | yes |
| SmolLM2 Q4_0, writing | 5% behind | equal | 200 against 195: **3% ahead** | yes |
| SmolLM2 bf16, writing | 3% behind | 3% ahead | 75 against 72.7: **3% ahead** | yes |
| SmolLM2 bf16, reading | 2% behind | **9% behind** | 850 against 689: **23% ahead** | yes |
| Llama 3.2 1B Q4_K_M, reading | 8% behind | **3% behind** | 208 against 198: **5% ahead** | yes |

The final race is the one of the night after, with 42 timed runs for each number ([RESULTS-phase5.md](../../bench/RESULTS-phase5.md)). 1 to 3% is about as much as two runs of the same program differ. No
change made a difference for writing in the race; for programs that use the settings of `scepter tune`, as the chat does, writing did become faster (below).

**Most of the gaps were not real.** The charger had been unplugged in the middle of the race with Qwen. Other programs, and once a forgotten one of our own, made everything half as
fast for a while. `tools/llm_speed.py` now waits while the laptop runs on battery, throws away what was measured then, keeps the laptop from going to standby, and shows the clock
of the processor for every row.

## Where the time goes when writing

SmolLM2-135M Q8_0, one token, for each of its 30 layers. "Before" is with the settings that `scepter tune` had chosen.

| Matrix | Size | Before | After | |
| --- | --- | --- | --- | --- |
| queries, keys, values | 0.59 MB | 44.5 us, 13.2 GB/s | 31.6 us | **18.6 GB/s** |
| attention output | 0.35 MB | 26.2 us, 13.4 GB/s | 18.4 us | **19.2 GB/s** |
| gate and up | 1.88 MB | 95 us, 19.8 GB/s | 98 us | 19.2 GB/s |
| down | 0.94 MB | 68.5 us, 13.7 GB/s | 47.4 us | **19.8 GB/s** |
| output layer (once) | 30.1 MB | 1673 us, 18.0 GB/s | 1655 us | 18.2 GB/s |

The memory delivers 20 to 22 GB/s. So every matrix is now at 85 to 95% of that, and **writing is limited by the memory and by nothing else**. About 8% of a token is spent between
the products: attention (about 13 us for a layer), SiLU, the norms, and the program itself.

**What the files contain.** A Q4_K_M file is not all Q4_K. The output layer of Qwen2.5 0.5B is Q8_0 and 37% of all bytes of a token, that of SmolLM2 is Q8_0 and 29%, that of
Llama 3.2 1B is Q6_K and 27%. Rows whose length is no multiple of 256 are Q5_0. Every one of these formats has a kernel of its own; none falls back to the plain one.

## Kept

| Change | What it brought |
| --- | --- |
| **The scales of 8 rows are computed at once when weights are unpacked for reading** (`scales_of`), and nothing is taken off for weights without a sign | Unpacking was 31% of the time of reading, and is 30 to 40% faster. Reading: Llama 3.2 1B +13%, SmolLM2 Q4_K_M +12%, Q8_0 +10%, Qwen2.5 0.5B Q4_K_M +11% |
| **bf16 weights are unpacked one strip at a time** (`block`: 16384 instead of 65536) | Reading: SmolLM2 bf16 +11% with short texts, +5% with long ones; Qwen2.5 0.5B equal |
| **Threads are no longer held on the fast cores while reading**, which had been added that morning | Reading, on a quiet laptop: SmolLM2 bf16 +11%, Llama 3.2 1B +8%, SmolLM2 Q4_K_M +2%. It had looked like a gain because another program was busy then |
| **Two blocks of Q4_K are taken from the same bytes at once** | Reading: Llama 3.2 1B +2% |
| **Products with weights have their own threshold for using several threads** (`WEIGHTS_ALONE`) | With the settings of `scepter tune`, writing: SmolLM2 Q4_K_M +24% (123 to 153 tokens/s), Qwen2.5 0.5B Q4_K_M about +5%. Without them, as in the race: nothing |
| The largest score is looked for 64 at a time (`argmax`) | 55 to 9 us for 49,152 scores, 178 to 39 us for 151,936: 0.6 to 0.7% of a token |

**Why the threshold was wrong.** `scepter tune` measures below which size one thread is faster than several, with small matrices of floats that are in the cache. For weights that is the wrong
question: they come from memory, and one thread cannot keep it busy. So three of the four matrices of a layer were computed by one thread. The race did not show it, because it runs
with the settings that everybody starts with.

## Tried, didn't help

| Idea | Result |
| --- | --- |
| Threads that wait do it quietly (`umwait`) | writing +1 to 2%, reading 2 to 6% slower; first alert and then quiet: reading 12 to 28% slower |
| Only the main thread on a fast core while writing | +1 to 2%, hardly more than the control |
| One thread for each core, the fast cores first | reading 8 to 10% slower than leaving it to Windows |
| The rows of a prompt in groups of 5 and 6 instead of 6 and a rest of 2 | nothing |
| 2, 3 or 5 threads for writing instead of 4 | 0 to 4% slower |
| Tasks of 8 or 4 rows instead of 16, more pieces for each loop | nothing |
| Attention on several threads from fewer tokens on | nothing; always on one thread: 4 to 7% slower |
| Asking for the next strip of weights while one is computed | nothing, before and after the faster unpacking |
| Other distances for asking for memory early | nothing |

## Not done

- **Weights rearranged once and kept in a file**, as llama.cpp does it when it opens a model. For writing there is nothing to gain: every matrix is at the limit of the memory. For
  reading it would save the unpacking, a quarter of the time that is left, at the price of a second copy of the model in memory or on disk.
- **One parallel section for a whole layer.** What it could save is a part of the 8% between the products.
- **The largest score found inside of the output layer.** Looking for it takes 9 to 39 us now, 0.1 to 0.2% of a token.

What would make writing faster on this laptop is more memory bandwidth: a second module.

## What went wrong on the way

The first version of the faster unpacking computed wrong numbers for Q6_K, and `llm_test --only small` stayed green. The wrong numbers were so wrong that the result was not a number, and
`not a number > limit` is false. The test now counts that as the worst result of all. It was seen to fail before the kernel was corrected, and every product of four real models was compared
with the plain kernel afterwards.
