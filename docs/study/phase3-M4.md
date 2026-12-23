# Phase 3, M4: cycles

Code: `cycle_capable`, `emit_cycle_visitors` and the `sct_drop_cyc` choice in
`compiler/scepter-codegen-c/src/emit.rs`; the collector in `runtime/scepter_rt.c` (search for
"cycle collector"); `may_cycle` in `compiler/scepter-ir/src/rc_opt.rs`. Tests: `tests/memory/14_*`
to `22_*`, `tools/rc_fuzz.py` (random `Nd` links).

## What it does

`a.next = b; b.next = a`, then nothing else refers to `a` or `b`: each still holds the other, so
reference counting never frees them. The cycle collector finds such groups and frees them, without
stopping the whole program to scan memory (it only looks at objects that just lost a reference).

## How it works

1. **The compiler rules out most cycles.** It draws a graph of object kinds ("a `Node` can point to
   a `list[Node]`, which can point to a `Node`") and keeps only the kinds on a loop. A struct of
   floats, a list of strings, a recursive enum tree: none can be on a cycle, so none pays anything.
2. **Possible roots.** When a cycle-capable object loses a reference but stays alive, the runtime
   writes it down: maybe it was the last link from outside into a garbage cycle.
3. **Trial deletion.** For all possible roots together: pretend to remove every reference that
   comes from inside the group (subtract along each edge). An object whose count is still above zero
   has a reference from outside: it, and everything it reaches, is alive; put those counts back.
   What is left at zero is reachable only from itself: garbage.
4. **Freeing garbage safely.** Put the counts back, hold each object, drop what they hold (strings
   and other acyclic children are freed the normal way), then return the memory.

## Key ideas

- **Pay only where it can matter.** The type graph is the cheapest filter there is: it costs nothing
  at run time and removes all cycle work from most programs.
- **Run at a safe point.** A drop can happen halfway through freeing another object; if the
  collector ran there, it could free memory that is still being walked. Allocations never happen in
  that state, so the collector waits for the next one.
- **Optimizations must keep the signals.** Layer 2 moved a reference into a list instead of
  dropping it, and so the collector never heard that `n.kids.append(n)` had become garbage. The
  random-program fuzzer found it in its first 300 programs.

## Three things to try changing

1. Lower `SCT_ROOTS_LIMIT` to 10 and run `tests/memory/17_cycle_many_in_loop.scep` with
   `SCEPTER_STATS=1`: how do the collection count and the time change?
2. Add a struct with a `list[str]` field only and check with `scepter emit-c` that it gets no
   `sct_ec_` function.
3. Print each object the collector frees (in `sct_collect_cycles`) and run
   `tests/memory/20_cycle_through_enum.scep`.
