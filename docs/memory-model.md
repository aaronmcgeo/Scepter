# The Scepter memory model (Atom Economy)

Scepter programs never free memory by hand and never pause for a garbage collector. Memory is
reference-counted, and the compiler works to make most of the counting disappear. This page is
updated at every Phase 3 milestone; sections marked *planned* are not built yet.

## What the programmer sees

Values (`i64`, `f64`, `bool`, `None`, enums whose payloads are all values) are copied. Heap values
(`str`, `list[T]`, structs, enums/`Option`/`Result` holding heap values) are references: `q = p`
gives two names for one object, exactly as in Python and in spec v0 (DQ-31, DQ-32). An object is
freed the moment the last reference goes away.

## Layer 1: precise reference counting (P3-M2)

**Objects.** Every heap object starts with a header:

```c
typedef struct sct_obj {
    uint32_t rc;            /* the reference count */
    uint16_t flags;
    uint16_t cls;           /* allocator size class, 0 = plain malloc */
    const sct_type *type;   /* name + drop_children(): drops the fields/elements/payloads */
    /* debug builds: a link in the list of live objects, and the allocating function */
} sct_obj;
```

Strings are a `{ptr, len, owner}` triple; `owner` is NULL for string literals, which live in the
program image and are never counted. Recursive enums keep their self-containing payloads in a small
box object.

**The allocator.** Objects of up to 512 bytes use 32 size classes of 16 bytes, each with a free list,
so an object that dies is the next allocation of that size. `-DSCT_NO_POOL` (used under the
sanitizers) sends everything to `malloc`/`free`.

**The pass.** `insert_rc` (`compiler/scepter-ir/src/rc.rs`) runs on SIR after the optimizer and
adds `dup x`, `drop x` and `x = move y`:

| Situation | What is inserted |
| --- | --- |
| A new value (`Box(...)`, a call result, `a + b` on strings) | nothing: the local takes the new reference |
| A value read out of something (field, list item, payload, constant, `x = y`) | `dup` the result |
| A value stored into something (field, list, payload, constant) | `dup` it first |
| A heap local is overwritten | `drop` the old value first |
| Function entry | `dup` every heap parameter (arguments are lent) |
| `return v` | `v` moves to a temp that is not dropped; every other heap local is dropped |
| A heap result nobody keeps | it goes to a temp that is dropped at once |

Example (`s = "a"; s = s + "b"; print(s)`):

```text
t0 = const 'a'
dup t0
drop s#1
s#1 = t0
t3 = s#1 + t2
dup t3
drop s#1          # the old "a" reference
s#1 = t3
print(s#1)
drop t0
drop s#1
drop t2
drop t3
return
```

`drop` empties the local, so dropping an empty local (or a literal) is a no-op.

**Checking.** Debug builds keep every live object in a list; at a normal exit, after the constants
are dropped, anything still alive is reported and the program exits with **71**:

```text
error: memory leak: 4 objects were never freed
  2 x Node, allocated in sct_f_main
  2 x list[Node], allocated in sct_f_main
```

A run-time error (exit 70) ends the program at once without freeing; the OS reclaims the memory.
`SCEPTER_STATS=1` prints allocation, free and reuse counts at exit in any build.

**Tests.** Every example, conformance, module and memory program runs under the leak tracker;
`tools/rc_fuzz.py` checks 300 random sharing/mutation programs against the prototype; Linux CI runs
them all under ASan, LSan and UBSan with `-DSCT_NO_POOL`.

## Layer 2: removing counts (P3-M3)

`atom_economy` (`compiler/scepter-ir/src/rc_opt.rs`) wraps layer 1 with passes before and after it.
`--no-rc-opt` turns layer 2 off, so the two can be compared (docs/atom-economy-report.md).
Snapshots of 10 functions before and after every layer: `compiler/scepter-ir/tests/snapshots/
memory_passes__*.snap`.

**Before counting.**

- *In-place string append.* `s = s + x` and `s += x` on strings become `s = append s, x`. The
  runtime appends into `s`'s buffer when nobody else holds it and there is room, and otherwise
  copies into a buffer 1.5x bigger, so building a string in a loop is linear, not quadratic. This is
  copy-on-write in place: a shared string is never changed.
- *Escape analysis.* A struct made by `new` whose local (and every copy of it) is only read from,
  written into, printed, or lent to a parameter that does not escape either, cannot outlive the
  function. It goes in a C local (`sct_slot_N`) with the stack flag: when its count reaches 0 its
  children are dropped and nothing is freed. Which parameters escape is solved for the whole
  program at once. In a loop, only an object that is never copied qualifies (the slot is reused on
  the next iteration).

**While counting: borrowed parameters.** A heap parameter that the function never assigns is lent
by the caller, whose own reference keeps the object alive for the whole call: no `dup` on entry, no
`drop` at return. Returning it adds one `dup` (the caller gets a reference of its own).

**After counting**, per function:

- *Borrowed reads.* `t = o.f; dup t` where `t` is then only looked at (field reads, `len`,
  `print`, comparisons, appending to it, as the object of a store) in the same block, and nothing in
  between can free anything (no call, no store that drops an old value, no `drop`): the `dup` goes
  and `t` is forgotten after its last use. This is what turns `a[i][k] * b[k][j]` into plain loads.
- *Ownership transfer.* A `dup` for a store or a copy, at the stored local's last use, is removed;
  the local is forgotten instead (`forget x`: emptied with no count change). The reference moves.
- *Empty-drop removal.* A forward analysis knows which locals are surely empty (every local starts
  empty; `drop`, `forget` and `move` empty one); their drops are deleted.

**In the C code.** Objects without counted children (a struct of floats, a box of an `i64` enum)
have no drop function at all (drop specialization: `NULL` in the type descriptor). Reuse in place
comes from the allocator: free lists are LIFO, so the object that just died is the memory of the
next one of its size (`SCEPTER_STATS` counts these as "reused").

Invariant after layer 2: a heap local owns exactly one reference while it holds a value, except a
borrowed parameter or a borrowed read, which owns none and is never dropped. The tests check it
end to end: all programs run leak-free under the debug tracker and the sanitizers, and
`rc_fuzz.py` compares 300 random programs with the prototype.

Not done in P3-M3 (see docs/phase3-report.md): compile-time reuse tokens (Perceus-style
`drop`-then-reuse of the same memory for a new object) and a scratch arena for temporaries.

### Quiet functions, shared snapshots, early drops

- A function that only looks at heap values (reads fields and items, compares, calls functions like
  itself) is **quiet**: nothing can be freed while it runs, so none of its locals needs a count. The
  compiler finds these functions over the whole program (`quiet_funcs`). `count` in
  bench/binary_trees.scep and `advance` in bench/nbody.scep change no count at all.
- `for x in xs` walks over a snapshot of `xs`. When nothing that runs during the loop changes a list of
  that type, the snapshot is `xs` itself (`share_snapshots`).
- A value is dropped **after its last use**, not at the end of the function (`early_drops`). A block that
  no longer needs a local drops it at its start; dropping an empty local does nothing.

## Aliasing (DQ-33)

`q = p` makes two names for one object, so the compiler never assumes that two references differ.
It proves it where that pays: in innermost `range` loops over lists of numbers (`loops.rs`). In front
of such a loop goes a guard that is evaluated once:

```text
ok = guard: 0 <= first index, last index < len(x), the same for y, and x != y
branch ok ? fast : original
```

- Indices of the form `a*i + b` reach their extremes in the first and the last iteration, so two checks
  cover the loop and the fast copy has none.
- Two list objects never share a buffer, so comparing the two pointers proves that the buffers are
  disjoint. In the fast copy the LLVM back end marks the accesses with `alias.scope` / `noalias`, and
  the C back end passes the buffers to the loop as `restrict` parameters. Nothing else in the generated
  code carries either.
- If the guard fails, the original loop runs with its checks: errors keep their position and everything
  before them happens as usual.

`tools/alias_test.py` shows a loop that vectorizes only because of the proof: with the metadata LLVM
makes vector additions, without it none. `tools/loop_fuzz.py` compares random loops, with lists that
are the same object and indices that run out of range, with the prototype.

## Cycles (P3-M4)

Reference counting alone cannot free a cycle (`a.next` holds `b`, `b.next` holds `a`): each keeps
the other's count above zero after the program lets go of both. Scepter handles them in two steps
(DQ-34).

**1. Which objects can be on a cycle (compile time).** The C backend draws the "may refer to" graph
of heap object kinds: a struct points to the kinds in its fields, a list to its element kind, a box
to its payload, looking through enum, `Option` and `Result` values. A kind is *cycle-capable* when it
is on a loop of that graph that passes through a struct or a list (boxes of recursive enums are
immutable: a tree of them can never close a loop). Everything else is acyclic and pays nothing:
its drops are the plain `sct_drop`, its type descriptor has no child walker. In the benchmarks so
far no kind is cycle-capable, so their C code has no cycle code at all.

**2. Trial deletion (run time)**, the synchronous collector of Bacon and Rajan (2001):

- A drop of a cycle-capable object that leaves it alive (`sct_drop_cyc`) remembers it as a
  *possible root*: it may now be the last thing holding a garbage cycle together.
- At 10,000 possible roots the collector runs, at the next allocation (a safe point: a drop can
  happen in the middle of freeing an object, an allocation cannot), and once more at exit.
- It subtracts the references that the roots and everything they reach hold on each other (gray).
  Whatever still has references is used from outside: its counts are restored, with everything it
  reaches (black). The rest is referenced only from inside the group: garbage (white).
- Garbage is freed in three steps: give back the counts along its own edges, hold every garbage
  object, drop everything they hold (acyclic children such as strings are freed normally), then
  release the memory. A debug check makes sure each count ends at exactly the hold.
- Each walk uses an explicit stack, so a 100,000-node ring cannot overflow the C stack.
- An object that reaches zero while it is a possible root keeps its memory (a zombie) until the
  collector takes it off the list.

**Interaction with layer 2.** Ownership transfer is skipped when a value that may be on a cycle is
stored into a container: moving the reference in would hide the drop that tells the collector to
look (`may_cycle` in `rc_opt.rs`; found by `rc_fuzz.py`). Stack objects are never possible roots:
they cannot be referenced from the heap.

**Tests.** `tests/memory/14_*` to `22_*`: two-node and self cycles, a doubly linked list, 30,000
garbage rings (the collector runs while the program runs), a live cycle that must survive
collections, a graph with back edges, a cycle through an enum payload, garbage that points to a live
object, a 100,000-node ring. `rc_fuzz.py` links `Nd` objects at random.

## Planned

- **A background cycle collector (Phase 7).** Today collections are synchronous: they run at an
  allocation once 10,000 possible roots are waiting, and at exit, and walk everything reachable from
  those roots. A concurrent or incremental collector would bound that pause for programs with large
  live cyclic graphs.
- **Reuse tokens** (drop-then-reuse at compile time) and **inline struct layout in lists**, if the
  benchmarks keep pointing at allocation and pointer chasing (bench/RESULTS.md).

## Threads: `par for` (P3-M7)

**Counts.** A count is a plain increment, except while a `par for` runs: then every thread, the main
one included, changes counts with atomic instructions (`sct_par_active`, DQ-35 as built). The flag
is written only by the main thread, before the workers wake and after they all finished, so reading
it needs no synchronization. Outside `par for` the cost is one well-predicted branch per count
change; inside, an atomic add or subtract.

**Why this is safe.** The race checker (E0415) guarantees that iterations write only their own
locals and their own `out[i]`; everything else they touch is read. Two threads may still add and
drop references to the same shared object at the same time (reading `items[k]` from many
iterations), which is exactly what the atomic counts cover. An object freed by a worker goes back
through the allocator under a lock.

**The runtime's shared state** (free lists, the debug leak list, statistics, the cycle collector's
roots, the error report) is protected by one lock, taken only while a `par for` runs. The cycle
collector never runs during a `par for` (collections wait for the next allocation after it); roots
found by workers are queued under the lock. Shortcut: the single lock serializes allocation inside
`par for` bodies; per-thread free lists are the upgrade if profiles show it.

**Lowering.** The body becomes a function `__par<k>(lo, hi, captured...)` that runs iterations
lo..hi; the loop becomes a call to it, so the RC passes and escape analysis see an ordinary call
(the iterations are independent, so the parallel run equals the sequential one). The back ends turn
that call into `sct_par_for(trampoline, env, lo, hi)`: env holds a pointer to each captured local of
the caller, which waits until the loop is done. The pool (Win32 threads on Windows, pthreads
elsewhere, 64 MB stacks) starts on the first `par for` with one thread per logical core
(`SCEPTER_THREADS` overrides); the range is cut into about 8 chunks per thread; every thread begins with
a part of its own, and whoever is ready takes half of what the slowest one has left.

**Tests.** `tests/par/`: correctness programs (shared structs, strings, nested lists, dicts and
sets, reference cycles made inside the body, edge cases, a run-time error) whose output must equal
the prototype's sequential run on both back ends, and the race checker's rejection tests.
