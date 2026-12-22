# Phase 3 report

Written as Phase 3 goes; finished at P3-M9.

## Built so far

- P3-M0: gate, decisions DQ-31 to DQ-40, spec v0.2 outline, sanitizer CI job.
- P3-M1: modules (`import`, `from ... import`), E0306 to E0308, `std` package seed.
- P3-M2: precise reference counting (object header, size-class allocator, `dup`/`drop`/`move`
  in SIR), debug leak tracker (exit 71), `tests/memory/`, `tools/rc_fuzz.py`, ASan/LSan/UBSan in CI.
- P3-M3: Atom Economy layer 2 (borrowed parameters and reads, ownership transfer, empty-drop
  removal, drop specialization, in-place string append, escape analysis to the stack);
  docs/atom-economy-report.md.
- P3-M4: cycle collection: cycle-capable object kinds found on the type graph, synchronous
  trial deletion (Bacon-Rajan) at a safe point; `tests/memory/14_*` to `22_*`.
- P3-M5: standard library: std.math, std.string, std.fmt, std.io, std.fs, std.time, std.random,
  std.env (Scepter on a small table of intrinsics), list methods, `dict` and `set`;
  docs/stdlib/, tests/stdlib/ (22 programs on both backends).
- P3-M6: the LLVM back end (textual IR + C helpers, LTO in release), `--backend`, `emit-llvm`;
  byte-identical to the C back end on all 290 debug and release runs (tools/backend_diff.py).

## Bugs found by the Phase 3 tests

- String concatenation read past the end of its left operand (ASan, M2).
- MinGW GCC `-march=native` release builds crashed on misaligned AVX stack stores (GCC bug 54412;
  Windows CI, after M2). Fixed with `-Wa,-muse-unaligned-vector-move`.
- The free lists never reused memory: `sct_free_obj` overwrote an object's size class with the list
  link and then read it back (found while measuring M3; the sanitizer builds run without pools,
  so they could not see it).
- Ownership transfer hid the drop that tells the cycle collector to look, so `n.kids.append(n)`
  leaked (rc_fuzz with random links, M4).
- Float text was wrong in two places on MinGW: printf rounds exact halves away from zero, and the
  17th digit of `print` could be off (1962311374373454.2 printed as ...454.3, a Phase 2 bug). The
  runtime now converts exactly (differential tests, M5).
- `s = f(s)` with an intrinsic or a list/dict method would have dropped the new value (the RC pass
  did not know those instructions could be redirected; found by review, M5).

## Not done

| Item | Why | Next step |
| --- | --- | --- |
| Compile-time reuse tokens (Perceus-style drop-then-reuse) | The LIFO free lists already hand the dead object's memory to the next object of its size; tokens would also skip the free-list push/pop | Phase 4 if profiles show allocator time |
| Scratch arena for temporaries | Stack allocation covers the non-escaping structs measured so far | Revisit with tensors (DQ-39) |
| Borrowed reads across blocks and calls | Kept conservative (any call ends a borrow) so the rule is easy to trust | Needs a "callee frees nothing" summary per function |
| Cycle collection cost on large live graphs | Each collection walks everything reachable from the possible roots (a 100,000-node ring is walked 10 times while it is built) | Generational or incremental marking; Phase 7's background collector |
| `map`, `filter`, `reduce` on lists | They need function values and generics | Phase 4, with generics |
| f-strings | DQ-04 kept them out of v0; v0.2 has `std.fmt` | A later language milestone |
| `{...}` literals for dict and set | Construction is `dict()` / `set()` plus assignments | Small parser change when wanted |
| LLVM aliasing metadata (`noalias`, TBAA) | DQ-33 allows it only where proven; there is no proof machinery yet | With the tensor work in Phase 4 (non-overlapping buffers) |
| LLVM debug info (DWARF line tables) | Correctness first; `-g` covers the C helpers and the runtime | Add `!DILocation` from SIR spans |
| LLVM back end on the Windows CI runner | Its clang targets MSVC; the back end is tested on Windows locally with MinGW clang and on Linux in CI | A MinGW clang on the runner |
| Stack allocation for loop sites with copies | The slot is reused each iteration; copies would need per-iteration liveness | Only if a benchmark needs it |
