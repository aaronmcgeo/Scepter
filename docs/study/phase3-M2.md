# Phase 3, M2: memory foundation (reference counting)

Code: `compiler/scepter-ir/src/rc.rs` (the pass), `runtime/scepter_rt.{h,c}` (object header, allocator,
leak tracker), `compiler/scepter-codegen-c/src/emit.rs` (object layout, `dup`/`drop` in C). Tests:
`tests/memory/` (made by `tools/make_memory_tests.py`), `tools/rc_fuzz.py`, the `rc_*` tests in
`compiler/scepter-ir/tests/passes.rs`.

## What it does

Phase 2 put every object in an arena that was never freed. Now every heap object (a string, a list,
a struct, a box for a recursive enum) carries a reference count and is freed the moment the last
reference goes away. Debug builds check at exit that nothing is left and exit with 71 if something is.

## How it works

1. **The object header.** Every heap object starts with `sct_obj`: a 32-bit count, flags, the
   allocator size class and a pointer to a type descriptor (`sct_type`: a name and a
   `drop_children` function that drops the fields, elements or payloads). Debug builds also keep
   every live object in a list, with the function that allocated it.
2. **The allocator.** Objects up to 512 bytes come from 32 size classes (16-byte steps) with a free
   list each, so a freed `Point` is the next `Point`'s memory. `-DSCT_NO_POOL` turns this off, so
   the sanitizers see each `malloc` and `free`.
3. **The pass (`insert_rc`).** It runs on SIR after the optimizer and adds three instructions:
   `dup x` (+1), `drop x` (-1, then the local is emptied) and `x = move y`. The rules: every heap
   local owns one reference; a value read out of something (a field, a list item, a payload, a
   constant, another local) gets a `dup`; a value stored into something gets a `dup`; a local is
   dropped before it is overwritten; parameters are dup'd on entry; at `return` the result moves to
   a temp that is not dropped and every other heap local is dropped.
4. **C.** `dup`/`drop` become `sct_dup((sct_obj *)p)` and `sct_drop(...)`. Strings carry an `owner`
   pointer (NULL for literals, so dropping a literal costs a NULL check). Enums and Options that can
   hold heap values get generated `sct_dup_<T>`/`sct_drop_<T>` helpers that switch on the tag.
5. **Exit.** `main` drops the constants, then `sct_rt_exit()` prints the leak report.

## Key ideas

- **Simple rules first, clever later.** This layer does many redundant `dup`/`drop` pairs on purpose:
  it is easy to prove correct. M3 removes them (borrow inference, pair cancelling, reuse).
- **Test memory three ways.** The debug leak tracker (every test), random programs (`rc_fuzz.py`, 300
  seeds), and ASan/LSan/UBSan on Linux. The sanitizers found a real bug the other two missed: string
  concatenation read past the end of the left string.
- **Run-time errors do not free.** A program that stops with an error exits at once; the OS takes
  the memory back. Only normal exits are checked for leaks.

## Three things to try changing

1. Run `SCEPTER_STATS=1 scepter run examples/19_particles.scep` and count the allocations; then guess
   how many M3's reuse should save.
2. Make `sct_drop` print the type name when an object dies, and watch the order objects are freed.
3. Delete the `dup` for stored values in `rc.rs` and see which tests fail, and how.
