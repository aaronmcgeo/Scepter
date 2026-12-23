# Where the small GPT spends its time (before)

Measured on 2026-12-22, at the start of Phase 4.5, on the laptop (i3-1215U, 6 threads, release build, the
machine otherwise idle). The model is the one in `bench/phase4/gpt.scep`: 4 layers, 6 heads, width 192, 128
positions, batch of 16, 1.8 million parameters.

The numbers come from the runtime's own timers: build with `SCEPTER_CFLAGS=-DSCT_PROFILE` and every kernel
and large operation reports how long it took in all. Training and inference were measured separately (10
timed runs each, after 5 warm-up runs). The timers add a little themselves, so the step times here (about
350 ms training, 102 ms inference) are higher than the clean benchmark figures (228 ms and 66 ms); the
**shares** are what matters.

## By kind of work

Share of the time, with how many items each call touched and how many millions of items went through per
millisecond.

### Training step

| What | Share | Calls | Items per call | M items/ms |
| --- | --- | --- | --- | --- |
| Matrix products, large | 46% | 795 | 2.66 M | 0.7 |
| Other work on each number | 25% | 4830 | small | low |
| Copies and moves | 10% | 1965 | small | low |
| GELU and softmax | 9% | 240 | 0.03 M | low |
| Matrix products, small (inside the heads) | 7% | 300 | 0.34 M | 0.2 |
| Adding gradients together | 2% | 180 | small | low |

97% of the step is in entries above 0.5%; the rest is spread over smaller ones.

### Inference

| What | Share | Calls | Items per call | M items/ms |
| --- | --- | --- | --- | --- |
| Matrix products, large | 44% | 255 | 3.65 M | 1.3 |
| Other work on each number | 20% | 945 | small | low |
| GELU and softmax | 16% | 120 | 0.03 M | low |
| Copies and moves | 10% | 495 | small | low |
| Matrix products, small (inside the heads) | 9% | 120 | 0.84 M | 0.6 |

## The largest single entries

Training:

| ms (10 steps) | Share | Calls | What |
| --- | --- | --- | --- |
| 648 | 10.3% | 120 | `matmul 16 x [128, 768] @ [768, 192]` at 56 G/s |
| 436 | 6.9% | 120 | `matmul 16 x [128, 192] @ [192, 768]` at 83 G/s |
| 361 | 5.7% | 60 | `matmul 1 x [192, 2048] @ [2048, 768]` at 50 G/s |
| 351 | 5.6% | 705 | `add(a, b)` |
| 345 | 5.5% | 60 | `matmul 1 x [768, 2048] @ [2048, 192]` at 52 G/s |
| 259 | 4.1% | 180 | `matmul 96 x [128, 128] @ [128, 32]` at 35 G/s |

Inference:

| ms (10 runs) | Share | Calls | What |
| --- | --- | --- | --- |
| 298 | 17.7% | 60 | `matmul 16 x [128, 768] @ [768, 192]` at 61 G/s |
| 207 | 12.3% | 60 | `matmul 16 x [128, 192] @ [192, 768]` at 88 G/s |
| 198 | 11.8% | 375 | `add(a, b)` |
| 171 | 10.2% | 60 | `exp(sub(a, b))`, the heart of softmax |
| 154 | 9.1% | 60 | `matmul 16 x [128, 192] @ [192, 576]` at 89 G/s |

## What this says

**The suspects the plan named, confirmed or rejected:**

| Suspect | Verdict |
| --- | --- |
| Attention as separate passes (QKᵀ, softmax, ·V) | **Confirmed.** The two small products are 7 to 9%, and softmax's `exp` alone is 10% of inference |
| Small products in the heads blocked badly | **Confirmed.** 35 G/s against 88 G/s for the large ones |
| Large matrix products | **Partly.** They are the single biggest item, and the same shape runs at 56 G/s one way and 83 G/s the other, so how a matrix is laid out matters more than it should |
| GELU | **Confirmed**, about 6% of inference in one kernel |
| Copies and moves | **Confirmed**, 10% in both, from views that must be made contiguous |
| Normalisation (LayerNorm) and its gradient | **Not separable yet**: it is inside "other work on each number", which is 25% of training over 4,830 calls |
| Embedding lookup and its gradient | **Rejected**, under 1% at this size |
| Allocation during a step | **Rejected.** After warm-up a step allocates nothing (counted in Phase 4) |
| Thread wake-up on small work | **Rejected** in the third round below: 1 to 14 us a loop |

**Reading it:** there is no single large cost. Matrix products are about 45%, and the rest is many passes
over tensors that are bigger than the caches. Fusing the attention block and the normalisations, and
improving the small-product path, are what the numbers point at.

**Honesty note:** these shares come from one run each on a laptop with two fast cores and four slow ones.
They are good enough to choose what to work on, not to quote as precise.

## Second round: why the matrix products are slower here than on their own

The same products, measured on their own with `bench/phase4/gemm_bench.c` (billions of multiply-adds per
second, best of 16 runs, 6 threads):

| Shape | On its own | Inside the GPT |
| --- | --- | --- |
| `[2048, 768] @ [768, 192]` | 138 to 164 | 56 |
| `[2048, 192] @ [192, 768]` | 155 to 166 | 66 |
| `96 x [128, 128] @ [128, 32]` | 101 to 119 | 44 |

So the kernel itself is fast enough. Four guesses, each tested, none of them the main reason:

| Guess | Measurement |
| --- | --- |
| The block sizes are wrong for these shapes | No: on their own they already run at 135 to 170 |
| The matrices are cold, not in any cache | 10 to 20% slower when they are, not 60% |
| The weight is a transposed view, so packing it reads one cache line per number | about 15% |
| A batch of 16 is run as 16 products, each packing the same weight again | No: the batch is joined into one product, 204 times a step (counted) |

**Correction (2026-12-23).** This section used to end with "what collapses is the gain from the threads"
and "waiting longer makes training worse (286 ms against 505 ms)". Both were wrong. The waiting experiment
was invalid: up to three benchmarks were running at once, and one of them showed the opposite. A table
also called a setting "4,000 tries" that was really 100,000. The third round below replaces all of it.
The "inside the GPT" column above is from the same evening; measured alone, those shapes run at 87, 115
and 57, so the gap is there but much smaller than the table says.

## Third round: is it the threads, or the slow cores?

The i3-1215U has two fast cores (four threads) and four slow ones. With `-DSCT_PROFILE` the thread pool
now reports where the time of its loops goes. One run with 6 threads, 20 training steps and 20 inferences:

| Loop takes | Loops | Total ms | Workers start after, us | Caller waits at the end, us | Threads busy |
| --- | --- | --- | --- | --- | --- |
| under 20 us | 241 | 4 | 0.5 | 3 | 75% |
| 20 to 100 us | 5,891 | 318 | 0.9 | 5 | 87% |
| 100 to 500 us | 7,347 | 1,819 | 4.9 | 29 | 88% |
| 0.5 to 2 ms | 3,483 | 3,395 | 12.7 | 76 | 91% |
| over 2 ms | 394 | 984 | 13.7 | 214 | 92% |

- **Waking the threads costs almost nothing**, and they are busy about nine tenths of the time.
- **Waiting for the last piece is about 9%** of the time in loops. A slow core is the last one 73% of the
  time. That is real, and it is also the most that any better way of sharing out the work could give.

What was tried, with `bench/phase4/ab.py` (72 timings each, 6 rounds, taking turns, nothing else running).
The numbers are times relative to the first row, with the lowest and highest round:

| Setting | Training | Inference |
| --- | --- | --- |
| 6 threads (now) | 1.00 | 1.00 |
| The same build again (the noise) | 1.04 (0.92 to 1.11) | 1.00 (0.83 to 1.06) |
| 4 threads | 1.08 (1.00 to 1.14) | 1.07 (0.90 to 1.15) |
| 5 threads | 1.06 (0.94 to 1.11) | 1.07 (0.90 to 1.09) |
| 8 threads | 1.05 (1.00 to 1.30) | 0.99 (0.85 to 1.23) |

| Setting (another run) | Training | Inference |
| --- | --- | --- |
| Pieces handed out as threads finish, 8 per thread (now) | 1.00 | 1.00 |
| Equal splits, one per thread | 1.16 (1.00 to 1.50) | 1.23 (1.09 to 1.55) |
| Pieces half the size | 0.98 (0.94 to 1.06) | 0.98 (0.91 to 1.07) |
| Matrix pieces a quarter of the size | 1.00 (0.92 to 1.16) | 0.97 (0.88 to 1.05) |
| One thread below 131,072 items (now 32,768) | 1.00 (0.90 to 1.05) | 0.99 (0.87 to 1.16) |
| One thread below 524,288 items | 1.14 (0.95 to 1.45) | 1.09 (0.96 to 1.13) |
| Threads look for work 100,000 times before sleeping (now 4,000) | 1.03 (0.82 to 1.11) | 1.01 (0.84 to 1.15) |

**What this says.** Handing out pieces as threads finish is worth 16 to 23% against equal splits, and the
pool already does it. Nothing else here differs from the noise, so nothing was changed. The slow cores do
help a little: 4 threads are not faster than 6.

**So why does six times the threads not give six times the speed?** With 6 threads the cores were busy 39%
longer than with 4, for the same work, and finished only a little sooner. The threads are not waiting,
they are slower. The likely reasons are memory (an `add` of 6 MB tensors moves about 27 GB a second, close
to what this laptop can do) and the chip's power limit; which of the two was not measured. Either way the
answer is less work and fewer passes over memory: fused softmax, normalisation and GELU.

**For anyone measuring here:** use `bench/phase4/ab.py`. It refuses to run beside another benchmark, builds
everything first, and shows the spread. Two runs of the same build differ by up to 4% in the median.

**Another mistake worth recording:** a count of zero joined batches came from a compiler built before the
change, because the runtime is built into `scepter.exe`. A debug build of the compiler now reads `runtime/`
from the repository, so an edit there always reaches the program and the build cache.
