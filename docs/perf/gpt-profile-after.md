# Where the small GPT spends its time (after)

Measured on 2026-12-23, after P45-M2, with the model, the laptop and the method of
[gpt-profile-before.md](gpt-profile-before.md): 4 layers, 6 heads, width 192, 128 positions, batch of 16, 6 threads.

## The result

Three programs taking turns, 5 rounds of 15 timings each, 12 s of rest before every run. Milliseconds, median:

| | Before M2 | After | PyTorch 2.16 | Before / PyTorch | After / PyTorch |
| --- | --- | --- | --- | --- | --- |
| Training step | 231.9 | 137.0 | 197.7 | 1.22 (1.06 to 1.42) | **0.70** (0.66 to 0.73) |
| Inference | 68.3 | 40.3 | 57.1 | 1.13 (1.03 to 1.59) | **0.72** (0.59 to 0.76) |

The ratios are medians over the rounds, with the lowest and the highest. Peak memory fell from 197 to 133 MB.

Two earlier runs that day are not used: the laptop was up to twice as slow for a while, for everything, and the
ratios to PyTorch went from 0.44 to 1.10 between rounds. "Before" against "after" stayed at 0.6 even then.

## What changed

| Before | Now | Why it helps |
| --- | --- | --- |
| Attention in 8 passes; the scores of all heads were a tensor of 6 MB | One task per head, 48 rows at a time | The scores of a block fit the first-level caches; what the causal mask hides is not computed |
| Its result was copied to join the heads | It is written in the order in which the heads are joined | No copy |
| The bias of a linear layer was a pass of its own | Added to each piece of the product when that is done | The piece is still in the cache |
| LayerNorm: several passes each way | One each way | |
| GELU: one pass, and about 7 on the way back | One each way | `erf` and its derivative share one `exp` |
| `reshape` of a tensor with gaps copied it | A view, where strides can express it | 12 copies less per step |
| The gradient of a slice was added by one thread | By all | |

## What is left

One run with the timers (they slow the program down, so only the shares count), training and inference together:

| What | Share |
| --- | --- |
| Matrix products | 72% |
| GELU and its gradient | 8% |
| Attention, both ways | 11% |
| LayerNorm, both ways | 2% |
| Everything else | 7% |

The products run at 72 to 104 billion multiply-adds a second here and at 135 to 170 on their own. That gap is the next
thing to look at. The bias and GELU could also move into the product that comes before them.

## Not faster

- The tested shapes are those of a small GPT. With very long texts the scores of a block no longer fit the first cache.
- The GPU still uses the composed versions (docs/gpu.md).
