# Phase 3, M7: `par for`

Code: `compiler/scepter-sema/src/race.rs` and `prototype/scepter_proto/race.py` (the race checker),
`par_for` in `compiler/scepter-ir/src/lower.rs` (outlining), the trampolines in both code
generators, and the thread pool at the end of `runtime/scepter_rt.c`. Tests: `tests/par/`
(written by `tools/make_par_tests.py`); speedup: `bench/par/measure.py`.

## What it does

```python
par for i in range(n):
    out[i] = work(i)
```

runs the iterations on every core at once, and prints exactly what the one-at-a-time prototype
prints. The compiler refuses bodies whose iterations could disturb each other (E0415, E0416).

## How it works

1. **The checker proves independence.** After type checking, each `par for` body is walked. Names
   visible before the loop are "outer". Assigning to one is a race. A value computed from an outer
   name is "tainted" (`row = grid[i]` may be the very list another iteration reads), so writing
   through it (`row.append`, `row[0] = 1`, `p.x = 1`) is a race too. The one exception is
   `out[i] = ...` with `i` the loop variable: every iteration owns a different item. Calls are
   handled with a summary per function: does it print, and which parameters can it change?
   Summaries are recomputed until nothing changes (recursion). Like C's `restrict`, the rule is a
   promise the compiler can rely on, except here it is checked.
2. **The body becomes a function.** `__par0(lo, hi, captured...)` runs iterations lo..hi. The outer
   variables it reads become parameters (found lazily, when the body's lowering looks a name up),
   and the loop becomes one call to it. Every later pass (reference counting, escape analysis)
   simply sees a call, which is valid because the parallel run equals the sequential one.
3. **The pool runs chunks.** The back ends turn that call into `sct_par_for(trampoline, env, lo,
   hi)`. `env` is an array of pointers to the caller's captured locals (the caller waits, so they
   stay alive); the trampoline unpacks them and calls the body. The range is cut into about 8
   chunks per thread; each thread grabs the next chunk with one atomic add until none is left.
4. **Counts become atomic during the loop.** Many iterations can read `items[k]` at once, and each
   read adds and drops a reference. While a `par for` runs, `sct_dup`/`sct_drop` use atomic
   instructions (a global flag picks the path); the allocator and the cycle collector's root list
   take a lock.

## Key ideas

- Data races are a compile-time error here, not a debugging session.
- Outlining keeps everything after the checker unchanged: the hard part is the proof, not the
  threads.
- Atomic operations are only paid for while parallel code runs.

## Things to try

1. Set `SCEPTER_THREADS=1`, `2`, `4` and time `bench/par/mandel_par.scep` with
   `scepter build --release`; then make the rows uneven (more iterations at the top) and see the
   chunking keep the threads busy.
2. Write a body that appends to an outer list and read the E0415 message; then rewrite it with
   `out[i]`.
3. In `race.py`, make `print` allowed and run `tests/par` against the compiled programs a few times:
   the lines come out in a different order each run, which is why it is rejected.
