# Atom Economy report

What the layer-2 memory optimizations (P3-M3) save, measured on Aaron's laptop (Intel i3 12th gen,
Windows 11, MinGW clang 16). Regenerate the tables with `python tools/atom_report.py` (it keeps
everything above the tables). Every number below comes from that script on this machine; nothing
is estimated.

## What is measured

- **static dup+drop**: `dup` and `drop` instructions in the SIR (`scepter check --dump-sir`).
- **executed count changes**: every increment or decrement of a reference count while the program
  runs (runtime built with `-DSCT_COUNT_RC`; a `drop` of an empty local is not counted, since it
  does no count change).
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
| `bench/fib.sct` | 0 → 0 | 0 → 0 (-) | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 | 43.5 → 32.9 ms |
| `bench/matmul.sct` | 26 → 3 | 75 → 3 (-96%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 231.7 → 236.0 ms |
| `bench/matmul2d.sct` | 50 → 3 | 672,534,351 → 771 (-100%) | 771 → 771 | 0 → 0 | 0 → 0 | 771 → 771 | 673.5 → 424.9 ms |
| `examples/15_matmul_lists.sct` | 51 → 3 | 71 → 9 (-87%) | 9 → 9 | 0 → 0 | 0 → 0 | 9 → 9 | 10.5 → 9.4 ms |
| `examples/19_particles.sct` | 23 → 7 | 148 → 98 (-34%) | 14 → 14 | 9 → 9 | 0 → 0 | 5 → 5 | 12.1 → 12.1 ms |
| `tests/memory/01_string_building.sct` | 46 → 19 | 153 → 94 (-39%) | 75 → 72 | 56 → 58 | 0 → 0 | 13 → 12 | 11.7 → 11.1 ms |
| `tests/memory/05_nested_lists.sct` | 52 → 8 | 79 → 35 (-56%) | 15 → 15 | 1 → 1 | 0 → 0 | 14 → 14 | 10.9 → 11.7 ms |
| `tests/memory/07_enum_trees.sct` | 56 → 10 | 49,412 → 18,912 (-62%) | 7,628 → 7,628 | 7,248 → 7,248 | 0 → 0 | 380 → 380 | 12.1 → 8.8 ms |
| `tests/memory/10_many_short_lived.sct` | 22 → 6 | 1,660,003 → 420,001 (-75%) | 420,001 → 220,000 | 419,995 → 219,996 | 0 → 200,001 | 5 → 3 | 15.3 → 14.6 ms |
| `tests/memory/12_huge_list.sct` | 14 → 5 | 9 → 5 (-44%) | 3 → 3 | 0 → 0 | 0 → 0 | 3 → 3 | 26.2 → 19.0 ms |

Each cell: layer 1 (`--no-rc-opt`) → layer 2. Time: best of 5 runs.
