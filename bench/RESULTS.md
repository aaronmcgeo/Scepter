# Benchmarks

Scepter against hand-written C, timed with [hyperfine](https://github.com/sharkdp/hyperfine)
(60 runs after 3 warm-up runs). Regenerate with `python tasks.py bench`.
All numbers below were measured; the analysis at the end was written from them.

## Machine

- CPU: 12th Gen Intel(R) Core(TM) i3-1215U
- Logical cores: 8
- Memory: 7.7 GB
- OS: Windows-11-10.0.26200-SP0
- C compiler (both sides): (built by Brecht Sanders) clang version 16.0.6
- Rust: rustc 1.100.1 (20ddd0171 2026-11-25)
- Timing tool: hyperfine 2.0.0
- Scepter commit: de95890 plus the in-place list growth, committed as 70dca0d

C reference flags: `-std=c11 -O3 -march=native -ffp-contract=off`. Scepter `--release` uses
`-O3 -march=native -fwrapv -ffp-contract=off` on the generated C: integer arithmetic wraps, bounds
and division checks stay on. `--unchecked` also removes those. See docs/decisions.md.

## fib: `fib(35)`: about 30 million recursive calls

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 53.0 ms | 54.2 ms | 41.4 ms | 5.8 ms | reference |
| Scepter --release | 55.7 ms | 58.8 ms | 46.8 ms | 9.0 ms | +5.1% |
| Scepter --release --unchecked | 55.0 ms | 55.0 ms | 41.2 ms | 5.9 ms | +3.8% |
| Scepter debug | 314.8 ms | 327.7 ms | 251.6 ms | 39.0 ms | +493.6% |

## matmul: 256 x 256 `f64` matrix multiply, 10 repetitions; flat `list[f64]` in Scepter, a flat array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 289.9 ms | 432.0 ms | 236.9 ms | 788.7 ms | reference |
| Scepter --release | 350.2 ms | 367.1 ms | 300.1 ms | 70.1 ms | +20.8% |
| Scepter --release --unchecked | 299.9 ms | 313.2 ms | 267.2 ms | 61.2 ms | +3.4% |
| Scepter debug | 2926.8 ms | 3143.2 ms | 2641.0 ms | 488.5 ms | +909.5% |

## matmul2d: the same multiply with `list[list[f64]]` in Scepter and a 2D array in C

| Program | Median | Mean | Min | Std dev | Versus C (median) |
| --- | ---: | ---: | ---: | ---: | ---: |
| C (hand-written) | 248.1 ms | 251.3 ms | 196.0 ms | 34.1 ms | reference |
| C (lists layout, no checks) | 231.0 ms | 236.2 ms | 193.7 ms | 28.9 ms | -6.9% |
| C (lists layout, bounds checks) | 272.4 ms | 279.9 ms | 216.7 ms | 42.6 ms | +9.8% |
| Scepter --release | 337.1 ms | 344.7 ms | 270.9 ms | 38.3 ms | +35.9% |
| Scepter --release --unchecked | 283.1 ms | 308.1 ms | 217.7 ms | 66.5 ms | +14.1% |
| Scepter debug | 1717.5 ms | 1868.3 ms | 1558.9 ms | 312.1 ms | +592.3% |

<!-- analysis -->

## CI (Linux) numbers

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

## Analysis (laptop)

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
