# Benchmarks

Scepter against hand-written C, timed with [hyperfine](https://github.com/sharkdp/hyperfine)
(15 runs after 2 warm-up runs). Regenerate with `python tasks.py bench`.
All numbers below were measured; the analysis at the end was written from them.

## Machine

- CPU: 12th Gen Intel(R) Core(TM) i3-1215U
- Logical cores: 8
- Memory: 7.7 GB
- OS: Windows-11-10.0.26200-SP0
- C compiler (both sides): (built by Brecht Sanders) clang version 16.0.6
- Rust: rustc 1.100.1 (20ddd0171 2026-11-25)
- Timing tool: hyperfine 2.0.0
- Scepter commit: 308c112

C reference flags: `-std=c11 -O3 -march=native -ffp-contract=off`.
Scepter `--release` compiles the generated LLVM IR (or C) with clang at
`-O3 -march=native
-fwrapv -ffp-contract=off`, with link-time optimization on the LLVM back end:
integer arithmetic wraps, bounds and division checks stay on.
`--unchecked` also removes those. See docs/decisions.md.

## Summary: time relative to C (1.00 = as fast as C, lower is faster)

| Benchmark | Scepter LLVM --release | Scepter C --release | Scepter LLVM --release --unchecked |
| --- | ---: | ---: | ---: |
| nbody | 2.07 | 2.26 | 2.18 |
| spectral_norm | 1.25 | 1.48 | 2.14 |
| binary_trees | 1.12 | 1.37 | 1.10 |
| fannkuch | 1.23 | 1.05 | 1.17 |
| mandelbrot | 0.95 | 0.99 | 0.97 |
| word_freq | 2.90 | 2.95 | 2.91 |
| fib | 1.13 | 1.31 | 1.16 |
| matmul | 1.45 | 1.36 | 1.19 |
| matmul2d | 1.36 | 1.12 | 0.93 |
| **geometric mean** | **1.41** | **1.45** | **1.41** |

## nbody: 5 bodies, 1,000,000 steps: float math, structs, loops

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 57.4 ms | 57.9 ms | 51.3 ms | 4.8 ms | reference |
| Scepter LLVM --release | 118.6 ms | 121.6 ms | 107.7 ms | 12.2 ms | +106.6% |
| Scepter C --release | 129.9 ms | 131.5 ms | 117.8 ms | 8.4 ms | +126.3% |
| Scepter LLVM --release --unchecked | 125.0 ms | 124.3 ms | 105.7 ms | 9.7 ms | +117.8% |

## spectral_norm: n = 1000, 10 power iterations: nested loops, calls

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 49.9 ms | 53.2 ms | 46.4 ms | 7.3 ms | reference |
| Scepter LLVM --release | 62.1 ms | 63.8 ms | 58.0 ms | 5.0 ms | +24.5% |
| Scepter C --release | 73.9 ms | 83.8 ms | 58.1 ms | 23.9 ms | +48.1% |
| Scepter LLVM --release --unchecked | 106.8 ms | 107.2 ms | 80.6 ms | 18.9 ms | +114.1% |

## binary_trees: trees of depth 4 to 16 built and walked: allocation, RC, reuse

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 547.4 ms | 559.7 ms | 522.1 ms | 32.7 ms | reference |
| Scepter LLVM --release | 613.6 ms | 651.1 ms | 579.5 ms | 109.0 ms | +12.1% |
| Scepter C --release | 748.9 ms | 746.5 ms | 679.9 ms | 43.5 ms | +36.8% |
| Scepter LLVM --release --unchecked | 604.6 ms | 605.4 ms | 571.2 ms | 27.2 ms | +10.5% |

## fannkuch: n = 10, every permutation: lists, integer ops

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 188.3 ms | 189.6 ms | 175.4 ms | 9.4 ms | reference |
| Scepter LLVM --release | 232.1 ms | 236.9 ms | 225.6 ms | 15.0 ms | +23.3% |
| Scepter C --release | 197.5 ms | 198.0 ms | 181.4 ms | 13.9 ms | +4.9% |
| Scepter LLVM --release --unchecked | 219.4 ms | 219.5 ms | 205.0 ms | 8.9 ms | +16.5% |

## mandelbrot: 1000 x 1000 points, at most 100 iterations: float math

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 96.3 ms | 96.3 ms | 91.8 ms | 2.7 ms | reference |
| Scepter LLVM --release | 91.3 ms | 92.1 ms | 87.2 ms | 3.6 ms | -5.2% |
| Scepter C --release | 94.9 ms | 95.7 ms | 90.7 ms | 4.0 ms | -1.4% |
| Scepter LLVM --release --unchecked | 92.9 ms | 94.0 ms | 88.5 ms | 5.2 ms | -3.5% |

## word_freq: 400,000 words written to a file, read back, split, counted in a dict: strings, maps, file I/O

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 30.2 ms | 32.0 ms | 27.6 ms | 5.3 ms | reference |
| Scepter LLVM --release | 87.7 ms | 91.5 ms | 76.5 ms | 16.5 ms | +190.0% |
| Scepter C --release | 89.1 ms | 92.0 ms | 86.5 ms | 6.8 ms | +194.6% |
| Scepter LLVM --release --unchecked | 87.9 ms | 95.7 ms | 83.4 ms | 12.8 ms | +190.8% |

## fib: `fib(35)`: about 30 million recursive calls

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 32.4 ms | 34.3 ms | 29.5 ms | 5.0 ms | reference |
| Scepter LLVM --release | 36.4 ms | 37.7 ms | 33.9 ms | 3.3 ms | +12.7% |
| Scepter C --release | 42.5 ms | 44.7 ms | 35.4 ms | 8.3 ms | +31.3% |
| Scepter LLVM --release --unchecked | 37.6 ms | 44.1 ms | 34.2 ms | 11.6 ms | +16.1% |

## matmul: 256 x 256 `f64` matrix multiply, 10 repetitions; flat `list[f64]` in Scepter, a flat array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 106.3 ms | 107.2 ms | 100.1 ms | 5.3 ms | reference |
| Scepter LLVM --release | 154.0 ms | 156.8 ms | 148.6 ms | 8.9 ms | +44.9% |
| Scepter C --release | 144.7 ms | 148.1 ms | 125.5 ms | 20.4 ms | +36.1% |
| Scepter LLVM --release --unchecked | 127.0 ms | 129.3 ms | 113.3 ms | 12.5 ms | +19.4% |

## matmul2d: the same multiply with `list[list[f64]]` in Scepter and a 2D array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 127.4 ms | 127.2 ms | 114.5 ms | 12.0 ms | reference |
| C (lists layout, no checks) | 109.6 ms | 111.9 ms | 101.6 ms | 6.7 ms | -14.0% |
| C (lists layout, bounds checks) | 131.8 ms | 136.3 ms | 120.9 ms | 17.1 ms | +3.5% |
| Scepter LLVM --release | 173.7 ms | 171.9 ms | 145.7 ms | 17.6 ms | +36.3% |
| Scepter C --release | 143.1 ms | 148.0 ms | 128.0 ms | 17.4 ms | +12.4% |
| Scepter LLVM --release --unchecked | 118.6 ms | 115.5 ms | 103.1 ms | 8.3 ms | -6.9% |

<!-- analysis -->

## Phase 3 analysis (v0.2)

Target (PHASE3_PROMPT.md): geometric mean within 10% of the C references, no benchmark worse than
1.5x. **Not met:** the geometric mean is 1.41x on the LLVM back end and 1.45x on the C back end;
nbody (2.1x) and word_freq (2.9x) are over 1.5x, and fannkuch, matmul and matmul2d are between 1.2x
and 1.5x. spectral_norm, binary_trees, mandelbrot and fib are within about 25%, mandelbrot at parity.

Noise: this laptop's i3-1215U mixes fast and slow cores (2 P + 4 E, 8 threads) and Windows moves
processes between them, so one run of the suite to the next moves single ratios by 10 to 30% (the
standard deviations are in the tables above; spectral_norm `--unchecked` measured 1.17x in one run
and 2.14x in the next). Read ratios under about 1.2x as "about equal". A run on a quiet Linux
machine (CI) is the next step for precise numbers.

**Linux CI (quieter machine).** The CI run of `5aae843` (AMD EPYC 9V45, 4 cores, Ubuntu, clang
21.1 with lld, 10 runs; the log has the full table) gives a geometric mean of **1.28x** on the LLVM
back end and 1.34x on the C back end: nbody 1.67, spectral_norm 1.00, binary_trees 1.54, fannkuch
1.19, mandelbrot 0.92, word_freq 3.63, fib 1.00, matmul 0.98, matmul2d 0.92 (LLVM). The same two
outliers, plus binary_trees just over 1.5x; the target is not met there either.

**Found and fixed during M8** (both made the LLVM back end look 2 to 5 times slower than it is):

1. *No LTO on Windows.* The driver looked for `ld.lld` with `Command::new("ld.lld")`, and on Windows
   Rust adds `.exe` only to a name without an extension, so the check always failed: release builds
   of the LLVM back end were linked without link-time optimization, every C helper (a float
   conversion, an integer division) stayed a real call. Fixed (`ld.lld.exe` on Windows).
2. *Helpers not inlined even with LTO.* The helpers are compiled with `-march=native` and carry its
   CPU attributes; the IR functions carried none, and LLVM never inlines a function into one with
   fewer CPU features. The driver now asks clang for the native `target-cpu`/`target-features` once
   and gives them to every IR function in release builds (which also lets the IR's own loops use
   AVX2). spectral_norm went from 5.8x to about 1.1x, nbody from 2.6x to 2.1x.
3. *An unfair benchmark (mine).* word_freq first built its syllable table as a new list on every
   call; the C version uses a static array. It is a module constant now, like in C.

**Why the remaining gaps** (measured with per-phase timers and the generated code):

- **nbody (2.1x):** the bodies are a `list[Body]` of heap objects: every `bodies[j]` is a bounds
  check, a pointer load, and a reference count up and down for the loop variable (51 count changes
  per step even after Atom Economy, docs/atom-economy-report.md, each with the `par for` flag test),
  and the stores through `b.vx` may alias the list, so values are reloaded. The C reference is a fixed array of 5 structs that the compiler unrolls completely
  and keeps in registers. Next: structs stored inline in lists (value layout), borrowing a loop
  variable read from a list across iterations, bounds-check hoisting.
- **word_freq (2.9x):** building the text appends syllable by syllable through the generic string
  append; counting does two hash lookups per word (`get_or`, then the store) and hashes every key
  twice; `split_whitespace` is Scepter code calling one intrinsic per byte. Next: a single-lookup
  update (`m[k] += 1`), `split_whitespace` as an intrinsic, caching string hashes.
- **matmul, matmul2d (1.3x to 1.45x):** bounds checks in the inner loop; `--unchecked` brings both to
  0.9x to 1.2x. Next: hoist the checks out of `for k in range(n)` loops when `n <= len(xs)` is known
  before the loop (LLVM can version the loop once the IR says the length is loop-invariant).
- **fannkuch (1.2x LLVM, 1.05x C):** bounds checks on every `perm[...]` access and the LLVM back end's
  allocas-and-branches IR; the C back end is at parity.
- **binary_trees (1.1x to 1.4x):** allocation is a free-list pop (faster than malloc); the cost is
  the `Option[Node]` box per child and the count updates. Atom Economy keeps it close to C.


## Phase 2 (v0.1) notes, kept for history

### CI (Linux) numbers

Measured by the GitHub Actions job of commit 70dca0d (AMD EPYC 7763, 4 cores, Ubuntu, clang 21.1,
hyperfine 1.19, 10 runs; the CI log has the full table). This machine is quiet: standard deviations are
under 1%, so these are the more precise numbers.

| Benchmark | C (hand-written) | Scepter `--release` | Versus C | `--unchecked` | Versus C |
| --- | ---: | ---: | ---: | ---: | ---: |
| fib(35) | 29.1 ms | 24.3 ms | -16.4% | 24.4 ms | -16.0% |
| matmul, flat | 351.4 ms | 316.9 ms | -9.8% | 350.3 ms | -0.3% |
| matmul, lists of lists (C: 2D array) | 351.0 ms | 233.3 ms | -33.5% | 209.8 ms | -40.2% |

Same-layout hand-written C for the lists-of-lists case: 191.7 ms (no checks) and 206.3 ms (checks), so
Scepter is +13% / +9% against C written with the same layout. The 2D array is slower than all of them
on this CPU: its rows are exactly 2048 bytes apart, so walking down a column hits the same cache sets
again and again; separately allocated rows are not aligned like that. On this machine Scepter is never
slower than the plain C reference. (Faster than C mostly means "laid out or scheduled differently by
the same C compiler", not a better algorithm.)

### Analysis (laptop, v0.1)

Target (PHASE2_PROMPT.md): within 10% of the hand-written C reference.

| Benchmark | Scepter `--release` | Target met? | Scepter `--release --unchecked` |
| --- | ---: | --- | ---: |
| fib(35) | +5% | yes | +4% |
| matmul, flat `list[f64]` | +21% | no | +3% |
| matmul, `list[list[f64]]` | +36% | no | +14% |

Noise: this laptop (i3-1215U, 8 GB, Windows) gives a standard deviation of 10 to 25% of the mean,
so differences under about 5% are not meaningful. The table uses medians of 60 runs.

**fib** compiles to the same machine code as the C version once the debug-only call counter is gone
(release builds do not count calls). The remaining few percent are within the noise.

**matmul** spends almost all its time in the inner loop `s += a[i*N + k] * b[k*N + j]`. What costs time:

1. *Bounds checks.* `--release` keeps them (E0502 must still be reported). Each check is a compare and
   a branch per access, and the check stops the C compiler from unrolling the loop as freely. Without
   them (`--unchecked`) the flat version is within 3% of C. This is the whole gap for the flat case.
2. *Layout, for lists of lists.* `b[k][j]` reads the row pointer, then the row's data pointer, then the
   number: three dependent loads instead of one. A hand-written C program with the same layout
   ("lists layout" rows) is within 10% of the 2D array, so the layout itself is cheap; the difference
   between that and Scepter is again the checks, plus the length load each check needs.
3. *Memory layout of grown lists (fixed during this milestone).* Lists used to grow by allocating a
   new buffer and leaving the old one in the arena, so the rows of a matrix were spread over twice the
   memory and fell out of the L2 cache: list-of-lists matmul was +160%. Lists now grow in place when
   their buffer is the newest allocation (`sct_arena_extend`), which packs rows together.

**Next steps** (Phase 3 and later, not done in v0.1):

- Bounds-check elimination: a `for k in range(N)` loop with `N <= len(xs)` known before the loop
  needs no check inside it. LLVM can do this with loop versioning once the backend emits LLVM IR.
- One allocation per list (header and data together) to remove one load per access.
- Real tensors (Orb, Phase 3+): a matrix should be a contiguous `Tensor[f64, N, N]`, not a list.
- Fused multiply-add: Scepter compiles with `-ffp-contract=off` so floats match the prototype
  bit for bit; a future "fast math" mode could allow FMA and vectorized reductions.
