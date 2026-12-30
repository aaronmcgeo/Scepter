# Known issues

Known in v0.6.0 (2026-12-30).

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

## A benchmark that is slower than in v0.5.0

`fannkuch` is 9% slower: it takes 1.09 times as long as in v0.5.0 (1.07 to 1.11, 80 rounds). It is an effect of where the code stands in memory: the machine code of the function is the same, byte for byte, but the runtime around it has grown, so the function stands at another address. Moved by 16 or 48 bytes, the same bytes are as fast as in v0.5.0, by 32 bytes 11% slower. Why the processor minds is not known. Aligning the
loops of all programs was tried for v0.5.0: it helps `fib` and makes `fannkuch` 7 to 40% slower, so nothing was changed. Any version can move a program to a better or a worse place.

This is accepted for v0.6.0 only. `python tasks.py bench-compare` goes on comparing `fannkuch` with v0.5.0, also after this release, so the slower time does not become the new measure.

## Language models

- With small models in 8-bit and Q4_0 files, llama.cpp writes 2 to 5% faster (`bench/RESULTS-phase6.md`).
- Threads get cores of their own only on Windows, on processors with fast and slow cores, and only in language models. On Linux and macOS the system decides where they run; whether tying them would help there has not been measured.
- When two programs with language models run at the same time on Windows with fast and slow cores, only one of them has its threads tied to cores. The other one writes with the same number of threads, which is too few for it: about 10 to 20% slower than
  with 4 (computed from other measurements, not measured itself). `--threads 4` or `SCEPTER_PIN=off` helps.
- Reading with Llama 3.2 1B was 9% slower than in v0.5.0 in one of two races, and equal in the other one. The reason is not known (`bench/RESULTS-phase6.md`).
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

## Long chains in `par for`

A chain of structs (`next: Option[Node]`) of any length is freed without trouble, but not in a `par for`: there a chain of hundreds of thousands ends with E0504, "recursion is too deep".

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
- On a Xeon at Kaggle (2 cores with 2 threads each), Scepter matches or slightly beats PyTorch from 256 up, at 4 threads, and is level with it at 256 and 512 with 2 threads. Two things are slower there (`bench/phase6/kaggle-matmul-rounds.md`): products of **128 x 128**, by 14 to 15% with 4 threads
  and 10 to 11% with 2 (threads tied to cores: 16 and 17%) (with one thread they are 9% faster), and products of **1,024 to 2,048 with 2 threads**: by 2 to 3% at 1,024, and by 10 to 12% at 1,536 and 2,048.
- Whether a product copies its left matrix first depends on the second-level cache (less than 512 KB for a core, and rows more than 1,024 numbers apart). That was measured on two processors only, an i3-1215U and a Xeon at Kaggle, and the cause is
  not proven: on other processors the other way may be faster, by a few percent.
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
