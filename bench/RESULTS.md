# Benchmarks

Scepter against hand-written C, timed with [hyperfine](https://github.com/sharkdp/hyperfine)
(20 runs after 2 warm-up runs). Regenerate with `python tasks.py bench`.
All numbers below were measured; the analysis at the end was written from them.

## Machine

- CPU: 12th Gen Intel(R) Core(TM) i3-1215U
- Logical cores: 8
- Memory: 7.7 GB
- OS: Windows-11-10.0.26200-SP0
- C compiler (both sides): (built by Brecht Sanders) clang version 16.0.6
- Rust: rustc 1.100.1 (20ddd0171 2026-11-25)
- Timing tool: hyperfine 2.0.0
- Scepter commit: e512a3e

C reference flags: `-std=c11 -O3 -march=native -ffp-contract=off`.
Scepter `--release` compiles the generated LLVM IR (or C) with clang at
`-O3 -march=native
-fwrapv -ffp-contract=off`, with link-time optimization on the LLVM back end:
integer arithmetic wraps, bounds and division checks stay on.
`--unchecked` also removes those. See docs/decisions.md.

## Summary: time relative to C (1.00 = as fast as C, lower is faster)

| Benchmark | Scepter LLVM --release | Scepter C --release | Scepter LLVM --release --unchecked |
| --- | ---: | ---: | ---: |
| nbody | 1.17 | 1.29 | 1.17 |
| spectral_norm | 1.17 | 1.13 | 1.10 |
| binary_trees | 0.42 | 0.41 | 0.41 |
| fannkuch | 1.25 | 1.12 | 1.27 |
| mandelbrot | 1.09 | 1.08 | 1.06 |
| word_freq | 1.73 | 1.77 | 1.83 |
| fib | 1.23 | 1.14 | 1.05 |
| matmul | 1.11 | 1.04 | 1.12 |
| matmul2d | 1.45 | 1.45 | 1.21 |
| **geometric mean** | **1.11** | **1.09** | **1.07** |

## Peak memory (MB, one run each)

| Benchmark | C (hand-written) | Scepter LLVM --release | Ratio |
| --- | ---: | ---: | ---: |
| nbody | 4.2 | 6.5 | 1.55 |
| spectral_norm | 4.2 | 6.5 | 1.55 |
| binary_trees | 11.8 | 22.6 | 1.92 |
| fannkuch | 4.1 | 6.5 | 1.56 |
| mandelbrot | 4.1 | 6.4 | 1.56 |
| word_freq | 8.3 | 21.6 | 2.59 |
| fib | 4.1 | 6.4 | 1.56 |
| matmul | 5.7 | 7.6 | 1.33 |
| matmul2d | 5.7 | 7.2 | 1.28 |

## nbody: 5 bodies, 1,000,000 steps: float math, structs, loops

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 55.1 ms | 56.8 ms | 48.0 ms | 6.3 ms | reference |
| Scepter LLVM --release | 64.7 ms | 68.6 ms | 61.9 ms | 7.5 ms | +17.5% |
| Scepter C --release | 71.0 ms | 79.2 ms | 59.1 ms | 23.5 ms | +28.9% |
| Scepter LLVM --release --unchecked | 64.7 ms | 65.9 ms | 60.2 ms | 4.4 ms | +17.4% |

## spectral_norm: n = 1000, 10 power iterations: nested loops, calls

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 52.6 ms | 53.0 ms | 49.6 ms | 2.4 ms | reference |
| Scepter LLVM --release | 61.7 ms | 63.1 ms | 55.8 ms | 5.2 ms | +17.2% |
| Scepter C --release | 59.3 ms | 59.4 ms | 56.0 ms | 2.4 ms | +12.7% |
| Scepter LLVM --release --unchecked | 57.9 ms | 57.9 ms | 53.3 ms | 3.0 ms | +10.1% |

## binary_trees: trees of depth 4 to 16 built and walked: allocation, RC, reuse

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 667.8 ms | 658.7 ms | 576.2 ms | 58.2 ms | reference |
| Scepter LLVM --release | 278.1 ms | 284.0 ms | 257.7 ms | 20.3 ms | -58.4% |
| Scepter C --release | 272.3 ms | 276.6 ms | 238.2 ms | 29.2 ms | -59.2% |
| Scepter LLVM --release --unchecked | 270.5 ms | 274.9 ms | 236.0 ms | 23.2 ms | -59.5% |

## fannkuch: n = 10, every permutation: lists, integer ops

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 203.3 ms | 213.9 ms | 190.3 ms | 25.0 ms | reference |
| Scepter LLVM --release | 253.4 ms | 263.4 ms | 227.6 ms | 31.8 ms | +24.6% |
| Scepter C --release | 228.7 ms | 233.9 ms | 213.6 ms | 16.0 ms | +12.5% |
| Scepter LLVM --release --unchecked | 258.0 ms | 269.7 ms | 238.6 ms | 29.2 ms | +26.9% |

## mandelbrot: 1000 x 1000 points, at most 100 iterations: float math

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 91.0 ms | 91.6 ms | 85.9 ms | 3.8 ms | reference |
| Scepter LLVM --release | 99.4 ms | 100.6 ms | 95.0 ms | 3.8 ms | +9.2% |
| Scepter C --release | 98.2 ms | 99.9 ms | 94.5 ms | 6.1 ms | +7.9% |
| Scepter LLVM --release --unchecked | 96.7 ms | 98.0 ms | 91.6 ms | 4.3 ms | +6.2% |

## word_freq: 400,000 words written to a file, read back, split, counted in a dict: strings, maps, file I/O

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 33.4 ms | 34.0 ms | 28.8 ms | 2.8 ms | reference |
| Scepter LLVM --release | 57.7 ms | 57.7 ms | 52.4 ms | 3.9 ms | +72.6% |
| Scepter C --release | 59.2 ms | 65.7 ms | 52.5 ms | 15.5 ms | +77.2% |
| Scepter LLVM --release --unchecked | 61.1 ms | 63.3 ms | 53.2 ms | 7.6 ms | +83.0% |

## fib: `fib(35)`: about 30 million recursive calls

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 31.6 ms | 32.3 ms | 29.7 ms | 2.5 ms | reference |
| Scepter LLVM --release | 38.7 ms | 39.5 ms | 32.3 ms | 6.1 ms | +22.7% |
| Scepter C --release | 35.8 ms | 38.0 ms | 33.9 ms | 4.3 ms | +13.6% |
| Scepter LLVM --release --unchecked | 33.1 ms | 33.8 ms | 29.9 ms | 3.8 ms | +4.9% |

## matmul: 256 x 256 `f64` matrix multiply, 10 repetitions; flat `list[f64]` in Scepter, a flat array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 117.6 ms | 134.4 ms | 107.4 ms | 60.6 ms | reference |
| Scepter LLVM --release | 130.6 ms | 150.3 ms | 112.3 ms | 39.0 ms | +11.1% |
| Scepter C --release | 122.9 ms | 127.6 ms | 111.6 ms | 15.0 ms | +4.5% |
| Scepter LLVM --release --unchecked | 132.3 ms | 129.9 ms | 113.4 ms | 9.8 ms | +12.5% |

## matmul2d: the same multiply with `list[list[f64]]` in Scepter and a 2D array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 110.4 ms | 115.5 ms | 104.4 ms | 14.7 ms | reference |
| C (lists layout, no checks) | 118.8 ms | 122.8 ms | 99.0 ms | 20.7 ms | +7.6% |
| C (lists layout, bounds checks) | 129.3 ms | 132.0 ms | 118.9 ms | 12.6 ms | +17.1% |
| Scepter LLVM --release | 159.7 ms | 161.1 ms | 135.9 ms | 15.9 ms | +44.6% |
| Scepter C --release | 160.1 ms | 157.5 ms | 131.4 ms | 17.2 ms | +44.9% |
| Scepter LLVM --release --unchecked | 133.9 ms | 133.8 ms | 116.5 ms | 10.9 ms | +21.2% |

<!-- analysis -->

## After the audit (2026-12-22, for v0.3)

The tables above were measured after the Phase 3 gaps were closed. Against the v0.2.0 numbers below, the
geometric mean went from 1.41x to **1.11x** on the LLVM back end and from 1.45x to **1.09x** on the C back
end. The target (within 10%, nothing over 1.5x) is met on average by the C back end and missed by one
point by the LLVM back end; **word_freq (1.7x) still misses the cap**.

- **nbody 2.07 -> 1.17:** `advance` only looks at heap values, so it does no reference counting at all,
  and `for b in bodies` no longer copies the list.
- **binary_trees 1.12 -> 0.42, faster than malloc and free:** trees are built with moves instead of
  counts, `count` does not count references, and a tree is freed right after its last use into the free
  list the next one takes its nodes from.
- **matmul 1.45 -> 1.11:** the bounds checks are done once in front of the inner loop. matmul2d (1.45)
  keeps one: `b[k][j]` reads a different row in every iteration.
- **word_freq 2.90 -> 1.73:** small copies and comparisons without a call into the C library, a hash of
  eight bytes at a time, and a dict that remembers the entry it found last. What remains is the shape of
  the program: `split_whitespace` builds a list of 400,000 strings (the 21.6 MB peak) where the C program
  counts while it scans.
- **Peak memory:** a Scepter program starts at 6.4 MB against 4.1 MB for C (a 64 KB output buffer, the
  runtime and its libraries). A node of binary_trees is a 16-byte header and two 16-byte options.

## Phase 3 analysis (v0.2.0, kept for history)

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
