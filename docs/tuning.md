# Kernels for your processor

A kernel is the small loop that does the arithmetic. The fastest one depends on the instructions that a processor has, and on its caches.
Scepter takes care of both. This page says how, and what you can change.

## Which kernels a program has

| Build | Kernels | Runs on |
| --- | --- | --- |
| normal (`run`, `build`, with or without `--release`) | for the processor of this computer (`-march=native`) | this computer, and others with the same instructions |
| `--portable` | all levels of the table below, chosen when the program starts | every 64-bit processor of the same family |

Build with `--portable` when you give a program to somebody else. A normal program that lands on a processor without its instructions
stops at once with [E0512](syntax-spec-v0.md) and says so, instead of crashing.

| Level | Needs | Products of matrices | Products with 8-bit numbers |
| --- | --- | --- | --- |
| `plain` | any x86-64 processor | 16 bytes at a time | no: weights become f32 |
| `sse4.2` | x86-64-v2 (2008) | 16 bytes | 16 bytes, three instructions for a step |
| `avx2` | x86-64-v3: AVX2, FMA, F16C (2013) | 32 bytes, 6 x 16 numbers | 32 bytes, three instructions |
| `avx2-vnni` | the same and AVX-VNNI (2021) | as `avx2` | 32 bytes, one instruction |
| `avx512-vnni` | x86-64-v4 and AVX512-VNNI (2019) | 64 bytes, 12 x 32 numbers | 64 bytes, one instruction |
| `neon` | any 64-bit ARM processor | 2 x 16 bytes, 6 x 16 numbers | 16 bytes, three instructions |
| `neon-dotprod` | ARMv8.2 with `sdot` | as `neon` | 16 bytes, one instruction |

- In a portable program only the kernels have levels. Everything else, also `vec[f32, 8]` in your own code, uses what every processor has.
  When all computers are the same, a normal build is the better choice.
- A portable program is about 0.8 MB larger. The first build takes some seconds longer.
- `SCEPTER_CPU=avx2` makes a portable program use another level, to compare or to test.
- `--verbose` (`-v`), or `SCEPTER_VERBOSE=1` for a program that is already built, says which kernels and settings are used:
  `scepter: avx2-vnni kernels on 12th Gen Intel(R) Core(TM) i3-1215U; settings from tune.json: ...`. In a program, `std.env.kernels()` and
  `std.env.processor()` say the same, and so does `/stats` in the chat.

**Tested on:** `plain` to `avx2-vnni` on an i3-1215U, and all five levels for x86-64 on a Xeon 6975P (a machine of the CI) and on Intel's emulator. The ARM
levels run on the ARM machine of the CI. **How fast the AVX-512 kernels are was never measured.**

## Settings

Block sizes, the number of threads and a few others come from:

1. the file of a measurement, if there is one for this processor;
2. otherwise the sizes of the caches, which the program asks the system for when it starts.

**They change how fast a program is and never what it computes**, not even in the last digit. Every product adds up in the same order
for every block size and every number of threads. `python tasks.py tune-test` compares 5 MB of numbers for ten settings and 1 to 13
threads.

```sh
scepter tune
```

measures for about 15 seconds and writes the file. Close other programs first, and plug the charger in. The first program that opens a
language model does a short version of it by itself (3 to 4 seconds, once), and says so.

| | Where |
| --- | --- |
| Windows | `%LOCALAPPDATA%\Scepter\tune.json` |
| Linux, macOS | `$XDG_CACHE_HOME/scepter/tune.json`, or `~/.cache/scepter/tune.json` |
| `SCEPTER_TUNE=<file>` | somewhere else |
| `SCEPTER_TUNE=off` | no file is read or written |

The file belongs to one processor, one kind of kernels, one number of threads and one version of Scepter; for anything else it is
ignored. You can edit it; impossible values are corrected. Delete it to go back.

| Setting | What it is |
| --- | --- |
| `depth` | rows of the right matrix in a block: a strip of them stays in the first-level cache |
| `rows`, `columns` | the part of the result that one task computes |
| `block` | numbers of packed weights that are unpacked at once: one strip in most cases (not measured) |
| `ahead` | how many bytes early memory is asked for |
| `serial` | for fewer items than this one thread works alone |
| `read_threads`, `write_threads` | of a language model |
| `memory`, `peak` | what this processor can do at most, in GB/s and GFLOP/s, for `/stats` |

A value is only changed when another one is at least 3% faster.

### Does measuring help?

On the i3-1215U, a little (2026-12-25, medians of 18 runs, taking turns):

| | Without | Measured |
| --- | --- | --- |
| SmolLM2-135M, Q8_0: reading 256 tokens | 1883 tokens/s | 1940 (+3%) |
| Qwen2.5-0.5B, Q4_K_M: reading 128 tokens | 585 | 614 (+5%) |
| Llama-3.2-1B, Q4_K_M: reading 64 tokens | 220 | 231 (+5%) |
| writing, all three | 110.7, 38.9, 20.8 | 110.2, 39.5, 20.8 (equal) |

All of it comes from reading with 8 threads instead of 6. That it is not more has a simple reason: the defaults were found on this same
processor. One of them was not the best: the tuner found that smaller tasks (4 strips of rows, not 8) make training a small GPT 4%
faster, and now that is the default everywhere. Expect more on a processor that is less like this one; nobody has measured that yet.

It also taught us how not to measure. The first tuner tried only products of 768 x 768 numbers and took a depth of 192. That made
these 8% faster and products of 512 x 512 numbers 20% slower. Now it takes the average over three sizes.

## Threads

Fast and slow cores work together. A loop is cut into about 8 pieces for each thread, and every thread starts with its own part. Whoever is
ready first takes half of what is left of the slowest one. Against one counter that hands out the pieces, which is what Scepter had before,
this made training a small GPT 5% faster, and changed nothing for language models. A product of 512 x 512 matrices on 8 threads is 2 to 3% slower with it; choosing by the amount of
work won that back and lost a part of the training. `SCEPTER_THREADS` sets the number of threads,
`std.env.set_threads` changes it.

**Which cores they run on is left to the system.** On a laptop where another program kept a core busy, reading a prompt with 4 threads was 18 to 34% faster when they
were held on the fast cores. On a quiet one it was 2 to 8% slower, because two threads on one fast core get in each other's way.

## Tests

`python tasks.py tune-test` checks the settings, the file (also damaged ones) and every level that the processor can run. `--suites` runs the large
test suites with each level. For processors that are not there, get [Intel's Software Development Emulator](https://www.intel.com/content/www/us/en/download/684897/intel-software-development-emulator.html),
unpack it into a folder without a space in its name, and set `SCEPTER_SDE` to `sde.exe`. Then a program starts on seven emulated
processors, from a Pentium 4 to a Sapphire Rapids, and has to choose the right kernels on each.

For your own experiments: `SCEPTER_PORTABLE=1` makes every build portable, and `SCEPTER_RUN_WITH="<sde> -hsw --"` puts something in front of
every program that `scepter run` starts.

## Evolution: a kernel for this very processor

`scepter tune` only turns the knobs of the kernels. This also changes the kernel itself:

```sh
scepter tune --evolve matmul                 # three minutes
scepter tune --evolve matmul --seconds 900   # longer finds more
scepter tune --evolve none                   # forget it
```

It breeds variants of the matrix product. Each has six genes: how many rows (`MR`) and vectors (`WIDE`) the innermost loop computes, how many steps are unrolled
(`STEPS`), and the sizes of the blocks (`depth`, `rows`, `columns`). The fastest ones are mixed and changed, and the children are measured.

**A variant that is only fast cannot win.** Each one first computes five products, which are compared with a plain loop, number by number, and with those of the
normal kernel, bit by bit. At the end the best three run against the normal kernel, 9 turns each. Only a winner that is at least 3% faster is kept. Then every
build on this computer uses it, except for `--portable`. It is kept in the [cache](compiler-architecture.md), in `evolved-kernels.txt`.

15 minutes on the i3-1215U (2026-12-26): 620 variants, none of them wrong, and this final:

| | GFLOP/s | |
| --- | --- | --- |
| the normal kernel (6 rows, 2 vectors) | 327 | |
| **4 rows, 2 vectors, 2 steps, depth 256, rows 3, columns 64** | **357** | **1.09x** |
| 4 rows, 2 vectors, 4 steps, depth 256, rows 4, columns 192 | 357 | 1.09x |
| 4 rows, 2 vectors, 1 step, depth 128, rows 3, columns 64 | 355 | 1.09x |

What that means for programs (`bench/phase4`, medians of 72 runs, taking turns):

| | 4 threads | 8 threads |
| --- | --- | --- |
| products of 256, 512, 1,024 numbers | 1.43x, 1.13x, 1.08x | 1.01x, 0.98x, 1.06x |
| a small network, training and using | 0.96x, 0.96x | 1.04x, 1.15x |
| a GPT, training | 1.03x | 1.03x |
| a GPT, using | 1.10x | 1.07x |

Textbooks compute as many rows as there are registers for, which is 6. This processor has two fast cores and four slow ones, and the slow ones seem to prefer 4;
that is a guess, the search does not say why. The normal kernel stays as it is, because one processor is no proof for the others.
