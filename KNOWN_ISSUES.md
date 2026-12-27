# Known issues

Known in v0.4.0 (2026-12-24) and in the code on the way to v0.5.0 (2026-12-27).

## LayerNorm: the gradient for `x` with gcc, for rows of one number

- **What:** compiled with gcc, the gradient for `x` is off by up to 0.000017 in the test, 1.7 times what it allows (0.00001).
  The exact result is 0. With clang the test passes.
- **When:** only for rows with a single number (`layer_norm_3x1` in `tests/orb_vs_torch/ops.py`). Results and the other
  gradients are within the limit.
- **Why:** rounding. The variance is 0, so the gradient is multiplied by 1 / sqrt(eps), about 316, and so is the rounding
  error of a fused multiply-add. Without that instruction (`-mno-fma`) gcc gives exactly 0. PyTorch's own f32 is off by
  0.00003 in the same place.
- **State:** the code is unchanged. The test allows 0.00004 for this one gradient: two roundings of f32 numbers around 1,
  times 316.

## Two benchmarks that are slower than in v0.4.0

`python tasks.py bench-compare` of 2026-12-27 failed for 2 of 30 rows, because they were more than 5% slower than v0.4.0 (`bench/history.md`):

- **The product of 512 x 512 matrices on 8 threads: 5 to 6% slower.** Measured again in 30 rounds: 5%, with v0.4.0 against itself at 0%. About half comes from the guard for laptops on
  battery: a waiting thread offers its core to others. Without it, 4 threads on 3 free cores write 8 tokens per second instead of 41, so it stays. Where the
  other half comes from is not known yet. With 4 and 6 threads the product is as fast as before.
- **`fib`: 15% slower in that race, 3 to 7% in 150 more runs.** The machine code of the function is identical, byte for byte; only its address in the program is another one, and moving
  the same code changes its time. Nothing is wrong in the code that Scepter makes, and nothing was changed.

## Benchmarks

- With 8 threads, products of 256 x 256 and 512 x 512 are not reliably faster than PyTorch's.
- `torch.compile` is measured only in Linux CI, in two runs (`bench/RESULTS-phase4_5.md`): the laptop lacks the compiler it
  needs.

## Two editor tests that failed once each

- "runs, checks and builds the file" (VS Code gave no exit code) and "fixes a misspelled name" (VS Code cancelled the
  request). Both failed inside the full `check`, right after the GPU and PyTorch tests.
- **State:** the causes are not known and nothing is fixed. On its own the suite then passed 20 times out of 20, and it has not
  failed in CI for these reasons.

## Debug builds with MinGW gcc 13.2 on Windows

- gcc rejects the `%zu` in the message about memory leaks, so `scepter run` without `--release` does not compile with it. clang
  works.
