# Phase 3, M3: Atom Economy optimizations

Code: `compiler/scepter-ir/src/rc_opt.rs` (all layer-2 passes), `borrowed_params` in `rc.rs`,
`sct_str_append` and the stack flag in `runtime/scepter_rt.{h,c}`. Tests: the snapshots in
`compiler/scepter-ir/tests/snapshots/memory_passes__*.snap`, every program under the leak tracker,
`tools/rc_fuzz.py` (now with stack structs and borrowed reads). Numbers: `tools/atom_report.py`
writes docs/atom-economy-report.md.

## What it does

M2's reference counting is correct but chatty: every read of a field, every parameter, every
copy changes a count. M3 removes the changes that cannot matter. On `matmul2d` that is 672 million
count changes down to 771, and the program runs about twice as fast.

## How it works

1. **Ask "who else keeps this alive?"** A parameter is kept alive by the caller, so the callee
   doesn't need its own reference (borrowed parameters). A value read out of a list is kept alive by
   the list, as long as nothing runs that could free the list (borrowed reads).
2. **Last use = move.** If a local is never read again after it is stored, the store can take the
   local's own reference instead of making a new one (ownership transfer).
3. **Know what is empty.** A forward analysis tracks which locals surely hold nothing; drops of
   those disappear. Many of layer 1's drops are of locals that were never assigned yet.
4. **Don't allocate what can't escape.** If an object never leaves its function, it can live in a
   C local (escape analysis). Its count still works; reaching 0 just doesn't call `free`.
5. **Mutate when unique.** `s += x` checks the count at run time: 1 means nobody can see the
   change, so the bytes are appended in place.

## Key ideas

- **Optimizations are claims; tests check them.** Each pass must keep the invariant "every local
  owns one reference, or is borrowed and never dropped". The leak tracker, the sanitizers and 300
  random programs check that end to end.
- **Measure before believing.** The first report showed 0 free-list reuses everywhere, which
  exposed an M2 bug: `sct_free_obj` linked the object into the free list, overwriting its own size
  class, and then read the class from it. Every object went onto list 0, which is never used.
- **Conservative is fine.** A borrowed read gives up at any call. That loses some wins but is
  easy to trust; later milestones can be braver where benchmarks show it pays.

## Three things to try changing

1. Run `scepter check --dump-sir --no-rc-opt` and then without the flag on
   `tests/memory/08_methods_mutating.scep`, and match each removed `dup` to the rule that removed it.
2. Allow a borrowed read across a call to a function that only reads (no stores, no drops). What
   would you need to know about the callee?
3. Make the string buffer grow by 2x instead of 1.5x and compare `SCEPTER_STATS` on a loop that
   appends 100,000 times.
