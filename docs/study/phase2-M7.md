# Phase 2, M7: performance

Code: `bench/` (programs, C references, `run_bench.py`), results in `bench/RESULTS.md`.

## What it does

Times Scepter programs against the same programs written by hand in C, with hyperfine, on one
machine, with one C compiler for both sides, and writes the numbers down with the machine details.

## How it works

1. Each benchmark exists as `.scep` and `.c`. Every build must print the same result before it is timed.
2. Variants: C, Scepter `--release`, `--release --unchecked`, and debug (for scale).
3. The report compares **medians**: on a laptop, background work makes single runs vary by 20%.
4. When a number looked wrong, the method was: look at the generated C, look at the assembly of the
   inner loop, then change one thing at a time. That found the real problem (list buffers left behind
   by growth spread the matrix rows out in memory), not the suspected one (the code itself).

## Key ideas

- **Measure before you optimize**, and compare against a reference that does the same work.
- **Same instructions can still be slower**: memory layout and caches matter as much as code.
- **Safety has a price you can name**: bounds checks cost 20% in matmul; `--unchecked` shows it.

## Three things to try changing

1. Run `python tasks.py bench` twice and compare: how much do the numbers move?
2. Remove `sct_arena_extend` from the list growth and run the list-of-lists benchmark again.
3. Change `-ffp-contract=off` to `on` for both sides of matmul. Faster? Do the printed sums change?
