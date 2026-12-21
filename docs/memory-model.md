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

## Layer 2: removing counts (P3-M3, *planned*)

Borrow inference, cancelling `dup`/`drop` pairs, drop specialization, in-place reuse and escape
analysis.

## Cycles (P3-M4, *planned*)

Reference counting alone cannot free a cycle (`a.next` holds `b`, `b.next` holds `a`). Types that
cannot form a cycle are found at compile time and skip all cycle work; the rest are handled by a
trial-deletion collector (DQ-34).

## Threads (P3-M7, *planned*)

Counts are non-atomic; objects reachable from a `par for` body use atomic counts (DQ-35).
