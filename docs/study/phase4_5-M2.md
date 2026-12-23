# Study note P45-M2: less work, fewer passes

Code: the end of [sct_kernels.c](../../runtime/tensor/sct_kernels.c). Numbers:
[gpt-profile-after.md](../perf/gpt-profile-after.md).

## The idea

The CPU can calculate much faster than it can fetch numbers from RAM. Attention used to be eight steps, and every step
walked through a tensor of 6 MB: read it all, change it, write it all back. The new code takes 48 rows, does **all**
eight steps with them, and goes on to the next 48. Same calculation, but the numbers stay in the small fast memory (the
**cache**) between the steps. In C terms: one loop with eight statements instead of eight loops over a big array.

## Step by step: one head of attention

1. Bring `k` and `v` into the order in which the matrix kernel reads them (packing), once.
2. 48 rows of `q` times `k`: the scores, 48 x 128 numbers, 24 KB.
3. Softmax of each row. Row 5 only looks at the columns up to 5: the rest is not computed at all.
4. The scores times `v`: 48 rows of the result, written where the next layer wants them.

## Key ideas

- **The mask is a gift.** A causal mask hides half of the scores. Computing them and then replacing them by minus
  infinity is wasted work.
- **Computing twice can be cheaper than remembering.** The way back needs the weights again. Keeping them would be the
  biggest tensor of the whole step, so they are computed again, in the cache.
- **Where you write matters.** The result of a head used to be copied to stand next to the other heads. Now it is written
  there in the first place.
- **The threads were never the problem.** The first profile blamed them, wrongly. It was the number of passes.

## What the tests found

- **A bug from v0.3.0:** `orb.arange(n) + at` crashed the compiler when `at` was a variable. No test did that until the
  new text generator needed it.
- **PyTorch was the wrong one, once.** For a row with a single number the gradient of LayerNorm is exactly 0. We gave 0,
  PyTorch 0.00003. The test now asks PyTorch to compute it in f64.
- **Too good to believe.** The first comparison said twice as fast as PyTorch. The laptop was slow at that moment and it
  hit PyTorch harder. With the old build in the same race that was easy to see.

## Three things to try

1. Set `ROWS` to `(MR * 40)` and build `bench/phase4/gpt.scep` again. The results stay the same. What about the time?
2. In `attention_body`, set `w = t` always. That undoes the gift of the mask. How much slower is inference?
3. Write a text with `tiny_gpt.scep -- --steps 1 --write 100`, then change `extend` back to `forward` over the whole
   text. The text stays the same; compare the time per character.
