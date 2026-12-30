# Phase 6 report

Goal: install Scepter in about a minute without Rust or an administrator, use every library of Python from it, call it from Python, and meet no confusing problem on the way. Release v0.6.0.

**The headline: one line installs it, and one line imports NumPy.**

```python
from python import numpy as np

a = np.arange(6).reshape(2, 3)
print(a.T @ a, a.mean())
```

## Exit criteria

| Criterion | State |
| --- | --- |
| Gate: v0.5.0 released, CI green, leftovers corrected or explained | ✅ |
| One build cache for the user, with a limit and `scepter clean` | ✅ nothing is written next to a program any more |
| Packages for Windows, Linux (x64, ARM) and macOS (Apple, Intel); one line to install; no Rust, no administrator, no C compiler | ✅ installed and removed on a machine of each kind in CI. **The line itself can only be tried when the release is there**; the release does that on three systems |
| `scepter doctor`; the extension fetches the compiler | ✅ |
| The audit of the first experience | ✅ each point has a test or is in [KNOWN_ISSUES.md](../KNOWN_ISSUES.md) |
| Python from Scepter: calls, conversions, exceptions, environments, one build for all versions, no leaks | ✅ 3.10 to 3.14 on Linux; 3.10 and 3.13 on Windows; 3.10, 3.11 and 3.13 on macOS |
| Scepter from Python, tensors both ways without a copy | ✅ arrays of NumPy and PyTorch go in without a copy when type and layout fit; what comes out is an array of NumPy |
| Programs without `main`, `with`, property tests with `--replay` | ✅ and `try ... except PyError`, which was not planned |
| Icons in the Explorer, on Linux and in VS Code | ✅ |
| A skill for coding agents, `scepter guide` | ✅ every program in both is run by a test |
| Speed: threads that know the cores, chats without an end | ✅ the threads only on Windows, for language models, on processors with fast and slow cores |
| Speed: faster than PyTorch for products of 256, 512 and 1,024 on a Xeon at Kaggle | ❌ **partly.** With 4 threads Scepter matches or slightly beats it, with 2 threads it is level at 256 and 512 and 3% slower at 1,024 (and 10 to 12% slower at 1,536 and 2,048, which were not part of the goal). That machine has no AVX-512, so the AVX-512 kernels are tested, but nobody knows their speed |
| Benchmarks, and no row more than 5% slower than v0.5.0 | ❌ **one of 30 rows:** `fannkuch`, 9%. And one of the six rows of language models was 9% slower in the final race, but not when it was raced again. See below |
| `python tasks.py check` and CI green | ✅ 20 of 20 jobs on the commit before this report |
| Documentation | ✅ |

## What was built

- **Installation** ([install.md](install.md)): packages for five systems, installers and uninstallers that only touch what is theirs, checksums, a C compiler (zig) that is fetched when there is none, `scepter doctor`.
- **The first experience** ([mistakes.md](mistakes.md), [errors.md](errors.md), [troubleshooting.md](troubleshooting.md)): help for 77 typical mistakes, `scepter explain`, umlauts and emoji in every console, clear words after a crash.
- **Python in Scepter** ([python.md](python.md)): `from python import ...`, the type `py`, exceptions with the traceback and the line of Scepter, `try ... except PyError`, tensors that share their memory with NumPy and PyTorch.
- **Scepter in Python** ([python-modules.md](python-modules.md)): `@export` and `scepter build --python-module`. One file for Python 3.10 and later (tested up to 3.14).
- **The language:** statements at the top level, [`with`](language/with.md), [property tests](testing.md), [`--overflow-checks`](overflow.md) for release builds.
- **Knowing things without the internet:** `scepter guide`, and [a skill](../skills/scepter/SKILL.md) for coding agents.
- **Speed** ([perf/phase6.md](perf/phase6.md)): cheaper calls from Python, a better kernel for products of matrices, threads of language models with a core of their own (Windows), [chats without an end](llm/endless.md).

## Speed

All tables, with ranges and the method: [bench/RESULTS-phase6.md](../bench/RESULTS-phase6.md). Laptop with an i3-1215U and 8 GB, on mains power.

**Against v0.5.0**, taking turns on the same day: the 21 rows with tensors and GPTs are 1.07 times as fast in the geometric mean, and 1.05 times together with the six rows of language models. A small GPT trains 8 to 12% faster, and its forward pass is 14 to 22% faster.

**`fannkuch` is slower: 1.09 times the time (1.07 to 1.11, 80 rounds).** The compiler gives LLVM the same code, apart from a note that the main function is not to be put into another one; the machine code of the function is the same, byte for byte. But the runtime around it has grown, so the function stands at another address. Moved by 16 bytes, the same bytes are as fast as before. Why the processor minds is not
known. It was accepted for this release only, and `bench-compare` goes on racing this program against v0.5.0, so that the slower time does not become the measure.

**Reading with Llama 3.2 1B** was 0.91 times as fast as in v0.5.0 in the final race. Raced again, it was 1.02 times (0.998 to 1.037) right after writing, and 0.99 times alone. Why it was slower the first time is not known; the mean above has the 0.91 in it.

**Against PyTorch:** training a GPT is 1.35 to 1.62 times as fast, its forward pass 1.20 to 1.70 times (4 and 8 threads). Products of 256 with 8 threads are only as fast.

**Against llama.cpp**, the same files, 4 threads, tokens per second:

| Model | Writing: Scepter | llama.cpp | Reading: Scepter | llama.cpp | Memory, MB: Scepter | llama.cpp |
| --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 135M, Q8_0 | 133 | 136 | 1744 | 538 | 171 | 181 |
| Qwen2.5 0.5B, Q4_K_M | 45.2 | 44.8 | 515 | 149 | 444 | 493 |
| Llama 3.2 1B, Q4_K_M | 25.3 | 23.4 | 215 | 199 | 864 | 1359 |
| Granite 3.1 1B with experts, Q4_K_M | 68.9 | 63.2 | 406 | 189 | 860 | 1470 |
| Llama 3.2 3B, Q4_K_M | 10.1 | 9.5 | 76.7 | 43.9 | 2102 | 3492 |

Scepter reads faster and needs less memory in all 10 rows of model and format. **In three of them it writes slower**, by 2 to 5%: small models in 8-bit and Q4_0 files.

**Python and starting:**

| | |
| --- | --- |
| A call from Python into Scepter | 46 ns; with two numbers 81 ns (a function of Python itself: 24 ns) |
| Mandelbrot set, called from Python | 21 times as fast as Python, 3 times as fast as NumPy |
| `scepter run` of a program that was built before | 112 ms (Python: 27 ms) |
| `scepter run`, nothing in the cache | 2.2 s |
| Installing a package, without the download of the C compiler | 4 to 21 s in CI, by system; 13 s on this laptop (one run each) |

## Tests

| Test | Result |
| --- | --- |
| Compiler, language server and formatter (`cargo test`) | 361 passed, and 20 of the exercises in `learning/` |
| Prototype (`pytest`) | 276 passed, and 63 of the exercises |
| Programs on both back ends and in release builds | 206 of 206; one of the runs leaves out 13 that need a debug build |
| Operations and a GPT against PyTorch | 476 of 476 and 61 of 61, in five ways of building; on the GPU 264 of 264 and 61 of 61 |
| Libraries of Python, and modules for it (`python-test`) | 69 of 69 with clang; with gcc 68 of 68 (one needs clang) |
| Model files, tokenizers, kernels, sampling, whole models (`llm-test`, `tune-test`) | all passed |
| Whole numbers that do not fit (`overflow-test`) | 465 cases, all right |
| Extension | 19 of 19 alone, 16 of 16 in a real VS Code |

## What the reviews found

Every larger change was read by a second agent that had not written it and only looked for mistakes. What it found was corrected, with a test that fails without the correction where a test is possible, or it is listed under "Not done".

| Part | Findings | The worst one |
| --- | --- | --- |
| Installation (two reviews) | 18 and 15 | the uninstaller could delete files that were not of Scepter |
| First experience | 19 | in `a \| b`, the first program took the console's settings away from the second |
| Python in Scepter | 17 | 12 of them were bugs, 5 were small things |
| Scepter in Python | 22 | `print` in a module can run any function of the module; the optimizer had left out checks of bounds because "print changes nothing" |
| `main`, `with`, property tests, `try` (four reviews) | 19, 7, 12 and 7 | the check for data races in a `par for` did not see lists that functions reach through variables at the top level |
| `--overflow-checks` | 4 | a wrong number could decide an `if` before anybody looked at it |
| Icons, guide, skill | 17 | the installer changed settings of other programs |
| Speed and the gaps of the last three milestones (seven reviews) | 7, 9, 12, 10, 7, 25 and 9 | freeing objects inside of a `__del__` of Python broke the memory |

## What went wrong in the work itself

- **v0.6.0 did not build a single program for some people on Windows:** those with the clang of LLVM and Visual Studio. The CI had gcc there, and the test of the packages had no compiler at all, so nobody saw it until the release was public and
  the line from the readme was tried. v0.6.1 corrects it on the same day, and now every supported compiler builds real programs on Windows, Linux (x64) and macOS (Apple silicon) before a release is published.
- **CI found what the laptop could not.** Modules for Python did not build with gcc, because the full check here uses clang. `scepter test` crashed with Python 3.11 on Linux and macOS. Both came out after a push, and both are corrected.
- **A gain of 8 to 22% that was 2 to 5%.** Two threads with cores of their own were compared with two free ones. But nobody wrote with two free threads before: it was four. And as people have it, each version with its own number of threads, it is between 1% slower and 7% faster.
- **The tuner chose worse numbers.** After threads had cores of their own, it took 6 threads for reading in some runs, and whole texts were read 7 to 14% slower. Now a value has to win twice.
- **gcc was two to three times slower** at products of matrices in v0.5.0, and no table showed it, because all of them were made with clang.
- **Numbers after an hour of tests are worthless.** The large GPT took 647 ms instead of 405 on a hot laptop. Now nothing is measured next to a check, and the laptop cools down before.

## Not done

| What | Why |
| --- | --- |
| The speed of AVX-512 | no computer with it; Kaggle's Xeon has none |
| Products of 128 x 128 with several threads: 10 to 15% behind PyTorch on Kaggle | the cause is not proven; with one thread Scepter is 9% faster |
| Products of 1,024 to 2,048 with 2 threads: 2 to 12% behind there | the same |
| Proving why copying the left matrix helps on one processor and not on another | the rule was measured on two processors only |
| Smaller things from the review of the kernel | none of them gives wrong results; each needs a race of its own |
| `fannkuch` as fast as in v0.5.0 | moving one program by 16 bytes would be made for this benchmark. A general way for all programs is tried later, and stays only if nothing gets slower |
| `--python-wheel` | the first thing to leave out; a module can be put into a wheel by hand |
| `with` for memory on GPUs and mapped model files | there is nothing to close: reference counting does it |
| A property test for quantizing and back | Scepter has no function that quantizes; the bounds of all formats are tested elsewhere |
| The quality of chats without an end in CI | the test needs a download and several minutes; it runs here |
| Two programs with language models at once | tried by hand; a test would depend on timing. What it costs is computed, not measured |
| Threads with cores of their own on Linux | built for Windows only; no Linux computer with fast and slow cores to measure it |
| Signed programs | that needs a certificate ([signing.md](release/signing.md)); Smart App Control of Windows 11 stops programs that are not signed |
| Virus scanners that really block, files in OneDrive, network drives | no such computer; only the messages are tested |
| Energy for each token | no way to read it was set up on the laptop |

## For the next phase

- **The standard library** is what people from Python will miss first: `json`, `csv`, paths, processes, regular expressions, dates. Today they come from Python.
- **Alignment of functions and loops for all programs**, raced on all benchmarks.
- **Products of 128 x 128**, starting with a small program that proves the cause.
