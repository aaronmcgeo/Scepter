# Atom Economy report

What the layer-2 memory optimizations (P3-M3) save, measured on Aaron's laptop (Intel i3 12th gen,
Windows 11, MinGW clang 16). Regenerate the tables with `python tools/atom_report.py` (it keeps
everything above the tables). Every number below comes from that script on this machine; nothing
is estimated.

## What is measured

- **static dup+drop**: `dup` and `drop` instructions in the SIR (`scepter check --dump-sir`).
- **executed count changes**: every increment or decrement of a reference count while the program
  runs (runtime built with `-DSCT_COUNT_RC`; a `drop` of an empty local is not counted, since it
  does no count change). Counted on a C back end build: the LLVM back end (the default since M6)
  writes its count changes inline in the IR, where the C macro cannot count them; the counts are a
  property of the SIR and the same on both back ends. Times are on the default (LLVM) back end.
- **heap allocations**, **reused** (an allocation served from a size-class free list, or a string
  appended in place), **on stack** (structs that escape analysis placed in a C local) and **peak
  live** heap objects: `SCEPTER_STATS=1`.
- **time**: release build (`--release`, no counting compiled in), best of 5 runs, wall clock,
  including process start (~10 ms on Windows: programs under ~15 ms are startup, not work).

Each cell shows layer 1 (`--no-rc-opt`: plain precise reference counting, P3-M2) → layer 2.

## The optimizations

| Optimization | What it removes |
| --- | --- |
| Borrowed parameters | the `dup` on entry and `drop` at return of every parameter the function never assigns |
| Borrowed reads | the `dup`/`drop` of a value read out of a container and only looked at while nothing can free the container |
| Ownership transfer | the `dup` for a store or a copy at a value's last use (it becomes a move) |
| Empty-drop removal | every `drop` of a local that is known to be empty |
| Drop specialization | the drop function of objects that hold no counted references (`NULL` in the descriptor) |
| In-place string append | a new string per `s += x` when `s` is the only reference (copy-on-write in place) |
| Stack allocation | heap allocation of structs that never outlive their function (escape analysis) |
| Reuse | the size-class free lists are LIFO: the memory of the object that just died is the next one of its size |

## Results

The big win is where reference counting sat in an inner loop: `matmul2d` read `a[i][k]` and
`b[k][j]` (rows of a `list[list[f64]]`) with a `dup`/`drop` pair each time. Borrowed reads remove
all of them, and the program runs 1.6x to 2.2x faster (two runs of the script on 2026-12-22; the
laptop's timings vary by that much between runs, the counts do not). Programs that make one object per iteration
(`many_short_lived`, `enum_trees`) keep the counting that is real work (creating and freeing those
objects) and lose the rest.

**The M8 benchmarks.** spectral_norm, fannkuch and matmul lose nearly all their count changes (their
lists are only read in the loops). nbody keeps 51 per simulation step (-39%): each `b = bodies[i]`
and `c = bodies[j]` in the loops is a named variable that is overwritten every iteration, and
borrowing does not cross loop iterations yet. binary_trees keeps 82% of its count changes: building
and walking trees is real ownership work (every node is created, linked, read and freed); its time
comes from the 15 million allocations, 97% of them served by the free lists. word_freq without layer
2 does not finish: `text += word` copies the whole text every time (quadratic, about 500 GB of
copying), which the in-place append of layer 2 makes linear. Peak memory against C was not
measured: the C references have no allocation counter (each Scepter object also carries a 16-byte
header, 40 bytes in debug builds).

## Cost of the cycle collector on acyclic programs (P3-M4)

None of the programs below has a cycle-capable object kind, so the collector adds nothing to their
generated code: the C that the M3 and M4 compilers emit differs only in the type descriptors,
which gained a third field (`NULL`, no child walker). The runtime adds one branch per allocation
(`collect_pending`, never taken) and one flag test when an object is freed.

Timed anyway (release builds, hyperfine, 15 runs each, M3 compiler `622e6dc` → M4, medians):
fib 49.7 → 48.9 ms, matmul 229.9 → 241.1 ms, matmul2d 354.9 → 283.8 ms, many_short_lived 14.6 →
15.5 ms, enum_trees 12.7 → 11.6 ms. The changes go both ways and are within this laptop's run-to-run
noise (the same binary varies by more than 20% between runs), so no overhead is measurable.

<!-- tables -->

| Program | static dup+drop | executed count changes | heap allocations | reused | on stack | peak live | time (release) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `bench/nbody.scep` | 49 → 17 | 83,000,144 → 51,000,066 (-39%) | 1,000,006 → 1,000,006 | 999,999 → 999,999 | 0 → 0 | 7 → 7 | 171.6 ms → 199.4 ms |
| `bench/spectral_norm.scep` | 29 → 3 | 289 → 3 (-99%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 163.3 ms → 131.5 ms |
| `bench/binary_trees.scep` | 60 → 26 | 164,145,902 → 134,174,094 (-18%) | 14,985,902 → 14,985,902 | 14,461,617 → 14,461,617 | 0 → 0 | 524,285 → 524,285 | 1393.3 ms → 1161.7 ms |
| `bench/fannkuch.scep` | 15 → 3 | 9 → 3 (-67%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 313.8 ms → 327.4 ms |
| `bench/mandelbrot.scep` | 0 → 0 | 0 → 0 (-) | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 | 156.2 ms → 203.0 ms |
| `bench/word_freq.scep` | 762 → 115 | not finished → 5,067,569 (-) | not finished → 396,495 | not finished → 1,840,066 | not finished → 0 | not finished → 9 | > 60 s → 193.6 ms |
| `bench/fib.scep` | 0 → 0 | 0 → 0 (-) | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 | 62.0 ms → 78.0 ms |
| `bench/matmul.scep` | 26 → 3 | 75 → 3 (-96%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 352.5 ms → 319.7 ms |
| `bench/matmul2d.scep` | 50 → 3 | 672,534,351 → 771 (-100%) | 771 → 771 | 0 → 0 | 0 → 0 | 771 → 771 | 804.3 ms → 423.4 ms |
| `examples/15_matmul_lists.scep` | 51 → 3 | 71 → 9 (-87%) | 9 → 9 | 0 → 0 | 0 → 0 | 9 → 9 | 27.9 ms → 20.5 ms |
| `examples/19_particles.scep` | 23 → 7 | 148 → 98 (-34%) | 14 → 14 | 9 → 9 | 0 → 0 | 5 → 5 | 80.8 ms → 25.0 ms |
| `tests/memory/01_string_building.scep` | 46 → 19 | 153 → 94 (-39%) | 75 → 72 | 56 → 58 | 0 → 0 | 13 → 12 | 18.9 ms → 24.6 ms |
| `tests/memory/05_nested_lists.scep` | 52 → 8 | 79 → 35 (-56%) | 15 → 15 | 1 → 1 | 0 → 0 | 14 → 14 | 15.4 ms → 11.7 ms |
| `tests/memory/07_enum_trees.scep` | 56 → 10 | 49,412 → 18,912 (-62%) | 7,628 → 7,628 | 7,248 → 7,248 | 0 → 0 | 380 → 380 | 29.3 ms → 21.4 ms |
| `tests/memory/10_many_short_lived.scep` | 22 → 6 | 1,660,003 → 420,001 (-75%) | 420,001 → 220,000 | 419,995 → 219,996 | 0 → 200,001 | 5 → 3 | 17.6 ms → 19.1 ms |
| `tests/memory/12_huge_list.scep` | 14 → 5 | 9 → 5 (-44%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 43.6 ms → 35.2 ms |

Each cell: layer 1 (`--no-rc-opt`) → layer 2. Time: best of 5 runs. "not finished": still running after 60 s, stopped.
