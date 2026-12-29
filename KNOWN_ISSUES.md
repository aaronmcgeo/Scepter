# Known issues

Known in v0.5.0 (2026-12-27).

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

- **The product of 512 x 512 matrices on 8 threads: 5 to 6% slower that night**, and between 2% faster and 2% slower in four more sessions the next morning, with the same program. 2 to 3% are the price of the way in
  which threads share the work of a loop since v0.4.0; in return training a small GPT is faster (1.5% in the same race). A choice by the amount of work was tried: it won this product and lost GPT training, so it was
  not kept. What the rest was is not known.
- **`fib`: 15% slower in that race, 3 to 7% in 150 more runs.** The machine code of the function is identical, byte for byte; only its address in the program is another one, and moving
  the same code changes its time by up to 15% on a fast core. Aligning loops in all programs was tried: it helps `fib` and makes `fannkuch` 7 to 40% slower, so nothing was changed.

## Language models

- They run on the CPU only: the back end for GPUs has no kernels for packed weights.
- Guesses from the text itself, which are on in the chat, can make a single answer slower: at worst 0.77 times the speed in 288 questions. `--no-lookup` turns them off.
- With a temperature, the same seed can give another text on another computer, because the number of guesses depends on the processor. At temperature 0 the text is the same.
- The speed of the AVX-512 kernels has not been measured.

## Windows Explorer

- *Run with Scepter* does not find a file with the name of a variable between two `%`, for example `%OS%.scep`. In a terminal it works.

## Libraries of Python

- An exception of Python in a function of the program that Python has called ends the program, unless the function was handed over in a `try` block: then it goes on through Python up to there. `attempt` does not catch it.
- Only the main thread can call functions of the program: no `ThreadPoolExecutor` with them.
- Free-threaded Pythons (3.13t) and PyPy are not supported.
- A module for Python that has an error in a function keeps the memory that the function had at that moment (not that of its arguments).
- In a module built without `--debug`, a recursion that never ends ends Python too: there the stack is smaller, and nobody counts.
- Libraries that open windows of their own (`plt.show()`) were not tested on macOS.

## `with` and property tests

- An error in a `par for` ends the program without `__exit__` of the `with` blocks around it. A crash (E0513) does not close anything either, and neither does a recursion that is too deep in a `--release` build.
- A property test that never ends is not stopped. With `--release`, one that calls itself too often ends all of them.
- A test that fails with an error keeps the memory it had at that moment, until the tests are over.

## Windows, macOS and Linux around Scepter

- A crash (E0513) says what has happened, and not in which line of the program. With `--unchecked`, the same program without it says that.
- While *Smart App Control* of Windows 11 is on, programs that you build do not start: they are not signed. Scepter can only say so.
- Not tested, because there was no such computer: a virus scanner that really blocks a program (only what Scepter says then), files that OneDrive has to fetch first, network drives.

## Benchmarks

- With 8 threads, products of 256 x 256 and 512 x 512 are not reliably faster than PyTorch's.
- On a Xeon at Kaggle, single products of matrices are 5 to 20% slower than PyTorch's (`bench/phase5/kaggle-2bf6ea4.md`). Training is faster there too.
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
