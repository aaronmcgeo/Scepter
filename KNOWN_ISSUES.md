# Known issues

Known in v0.6.1 (2026-12-30).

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

## A benchmark that depends on its place in memory

`fannkuch` was 9% slower in v0.6.0 than in v0.5.0 (1.07 to 1.11 times the time) with the same machine code, only at another address. In the last race it was 3% slower (v0.5.0 against itself: 1%). Any version can move a program to a better or a worse
place. Nine general rules for the placement of code were raced on nine programs, and none was good for all of them: loops at multiples of 64 bytes make `fib` 11% faster on a fast core and 43% slower on a slow one
([docs/perf/phase6_5.md](docs/perf/phase6_5.md)). `python tasks.py bench-compare` goes on comparing `fannkuch` with v0.5.0, so a slower time does not become the new measure.

## Language models

- With small models in 8-bit and Q4_0 files, llama.cpp writes 2 to 5% faster (`bench/RESULTS-phase6.md`).
- Threads get cores of their own only on Windows, on processors with fast and slow cores, and only in language models. On Linux and macOS the system decides where they run; whether tying them would help there has not been measured.
- Two programs with language models at the same time share the computer evenly. On Windows with fast and slow cores, small models could write 12% faster then with four threads each and without cores of their own (Qwen2.5-0.5B; Llama 3.2 1B: no difference). For that the programs would have to know of each other ([docs/perf/phase6_5.md](docs/perf/phase6_5.md)).
- They run on the CPU only: the back end for GPUs has no kernels for packed weights.
- Guesses from the text itself, which are on in the chat, can make a single answer slower: at worst 0.77 times the speed in 288 questions. `--no-lookup` turns them off.
- With a temperature, the same seed can give another text on another computer, because the number of guesses depends on the processor. At temperature 0 the text is the same.
- The speed of the AVX-512 kernels has not been measured.

## Windows Explorer

- *Run with Scepter* does not find a file with the name of a variable between two `%`, for example `%OS%.scep`. In a terminal it works. Corrected in the next version.

## Libraries of Python

- Only the main thread can call functions of the program: no `ThreadPoolExecutor` with them.
- Free-threaded Pythons (3.13t) and PyPy are not supported.
- A function of a module for Python that ends with an error can leave one reference too many on an object that was there before the call. Then that object is not freed later. What the function had made itself is freed, but only when no other call of the module is running, in this or another thread, and in a module with very many objects (more than 200,000) only when enough has come together.
- In a module for Python, a recursion that never ends inside of a `par for` ends Python too: there nobody looks at the stack.
- Libraries that open windows of their own (`plt.show()`) were not tested on macOS.

## `with` and property tests

- An error in a `par for` ends the program without `__exit__` of the `with` blocks around it. A crash (E0513) does not close anything either, and neither does a recursion that is too deep in a program that was built with `--release`.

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
