# Phase 3 report

Phase 3 (v0.2.0, 2026-12-22): Atom Economy memory, modules, the standard library, the LLVM back end
and `par for`. Built in autonomous mode; every decision is in docs/decisions.md.

## Exit criteria (PHASE3_PROMPT.md, section 2)

| Criterion | Status |
| --- | --- |
| Memory: the arena replaced by Atom Economy; zero leaks (leak tracker everywhere, ASan/LSan on Linux CI) | ✅ |
| Memory efficiency report per benchmark (count changes before/after, heap vs stack, reuse, peak) | ✅ measured for Scepter; peak against C not measured |
| Cycles reclaimed; tests for graphs, doubly linked lists, back pointers | ✅ |
| Standard library (strings, lists, maps, sets, formatting, files, math, time, random, arguments), docs and tests | ✅ |
| Modules as specified; the standard library imported like user code | ✅ |
| LLVM back end: identical output to C on the full suite; default where available | ✅ |
| Aliasing: `noalias`/`restrict` only where proven, a loop that vectorizes because of it | ✅ after v0.2.0 (tools/alias_test.py) |
| SIMD vector types and `par for`, races rejected at compile time | ✅ `vec` after v0.2.0 (tests/native/) |
| Benchmarks: geometric mean within 10% of C, none over 1.5x | ❌ at v0.2.0: laptop 1.41x (LLVM) / 1.45x (C), Linux CI 1.28x / 1.34x. After the audit 1.11x / 1.09x on the laptop; word_freq (1.7x) is still over 1.5x |
| CI green on Linux and Windows; sanitizer jobs green | ✅ (run of `5aae843`, tagged v0.2.0) |
| Docs, CHANGELOG, devlog 004 draft, tag `v0.2.0`, GitHub release | ✅ |

## Built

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
- P3-M7: `par for` on a thread pool (Win32 threads / pthreads, lazily started, one per logical
  core, `SCEPTER_THREADS`), bodies outlined into functions, atomic reference counts while a loop
  runs, and the race checker in both checkers (E0415, new E0416). tests/par/: 8 correctness and 4
  rejection programs; backend_diff 314/314 identical. Speedup on `bench/par/mandel_par.scep`
  (1200x1200, release, best of 5, i3-12th gen, 4 cores / 8 threads):

  | back end | 1 thread | 2 | 4 | 8 |
  | --- | --- | --- | --- | --- |
  | C | 0.299 s | 1.78x | 2.85x | 4.29x |
  | LLVM | 0.330 s | 2.08x | 3.56x | 4.90x |

- P3-M8: benchmarks (bench/RESULTS.md): nine programs on C, Scepter LLVM and Scepter C. Geometric
  mean 1.41x C (LLVM) and 1.45x (C back end): the 10% target is **not met**; nbody (2.1x) and
  word_freq (2.9x) exceed 1.5x. The analysis and next steps are in bench/RESULTS.md. Two LLVM
  back end bugs found and fixed on the way (no LTO on Windows; helpers never inlined).

## Finished after v0.2.0

The gaps left at the release were closed at the start of Phase 4 (released with v0.3.0):

- **Aliasing**: loop guards that prove buffers disjoint and indices in range (docs/memory-model.md).
- **SIMD `vec`**: on a 4096-item dot product 7 to 10 times as fast as the plain loop, which compilers
  must keep scalar (bench/par/dot_vec.scep).
- **Atom Economy**: quiet functions, shared `for` snapshots, moves into new containers, drops at the last
  use, in-place growth of long strings.
- **ThreadSanitizer** on tests/par: found the debug call counter and one flag of the runtime being
  touched by all threads (harmless values, still data races); fixed.
- **Race checker**: it accepted `out[i] = out[i - 1]`. Fixed in both checkers.
- **Peak memory against C** is part of `python tasks.py bench`.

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
- Clang on Windows reports its target as `x86_64-w64-windows-gnu`, which the driver did not
  recognize as MinGW: clang builds never got the 64 MB stack (`-Wl,--stack`). Found when M7 added
  `-pthread` for non-Windows targets and clang builds crashed (M7).
- Thread-local storage crashes with the MinGW clang 16 set-up (a 3-line `_Thread_local` program
  segfaults), so the debug call-depth counter pauses during `par for` instead (M7).
- Linux CI had no `ld.lld`, so its LLVM release builds had no LTO either and ran up to 2.9x slower
  than the C back end; LLVM is now the default only where lld exists, and CI installs it (M9).
- tools/atom_report.py counted almost nothing on the LLVM back end (the default since M6): its count
  changes are inline IR, which `-DSCT_COUNT_RC` cannot instrument. It counts on the C back end now
  (M8).
- Windows release builds of the LLVM back end never used LTO: `Command::new("ld.lld")` does not
  find `ld.lld.exe` (Rust adds `.exe` only to a name without an extension), so the lld check always
  failed (M8, benchmarks).
- Even with LTO no C helper was inlined into the IR: the helpers carry `-march=native` CPU attributes
  and the IR functions none, and LLVM refuses to inline across that (M8, benchmarks).
- `s = f(s)` with an intrinsic or a list/dict method would have dropped the new value (the RC pass
  did not know those instructions could be redirected; found by review, M5).

## Recommendations for Phase 4

1. **Tensors first, as values with an inline buffer**: `Tensor[f32, N, M]` as one contiguous
   allocation with the shape in the type (compile-time shape errors), reference-counted like any
   object but never holding other objects (no cycles, no per-element counts).
2. **`grad`** on the SIR of a function over tensors (reverse mode, the tape as an arena that dies
   at the end of the step: the scratch arena that DQ-39 left for this).
3. **Orb on CPU**: matmul, softmax, layer norm written in Scepter with `par for` over rows and the
   SIMD `vec` types that moved here; compare with PyTorch on CPU on the laptop.
4. **The speed debts from M8 before building on them**: structs stored inline in lists, bounds-check
   hoisting, LLVM `noalias` for non-overlapping tensor buffers (the aliasing criterion), and a quiet
   Linux machine for benchmark numbers.
5. **Vulkan** after the CPU path is right: the same tensor operations as compute shaders.

## Not done

| Item | Why | Next step |
| --- | --- | --- |
| Compile-time reuse tokens (Perceus-style drop-then-reuse) | The LIFO free lists already hand the dead object's memory to the next object of its size; tokens would also skip the free-list push/pop | Phase 4 if profiles show allocator time |
| Scratch arena for temporaries | Stack allocation covers the non-escaping structs measured so far | Revisit with tensors (DQ-39) |
| Cycle collection cost on large live graphs | Each collection walks everything reachable from the possible roots (a 100,000-node ring is walked 10 times while it is built) | Generational or incremental marking; Phase 7's background collector |
| `map`, `filter`, `reduce` on lists | They need function values and generics | Phase 4, with generics |
| f-strings | DQ-04 kept them out of v0; v0.2 has `std.fmt` | A later language milestone |
| `{...}` literals for dict and set | Construction is `dict()` / `set()` plus assignments | Small parser change when wanted |
| LLVM debug info (DWARF line tables) | Correctness first; `-g` covers the C helpers and the runtime | Add `!DILocation` from SIR spans |
| LLVM back end on the Windows CI runner | Its clang targets MSVC; the back end is tested on Windows locally with MinGW clang and on Linux in CI | A MinGW clang on the runner |
| Benchmark target: no benchmark over 1.5x | word_freq is at 1.7x: it builds a list of all words where C counts while it scans | A lazy `split`, or reading words from a cursor |
| Per-thread free lists for `par for` | One runtime lock serializes allocation inside `par for` bodies; the measured bodies allocate little | When a profile shows the lock |
| `par for` over a list, with a step, over u64 | These run on one thread (correct, not parallel) | Chunk list indexes the same way as ranges |
| E0504 inside `par for` bodies (debug) | Call depth is not counted there (no working thread-local storage on MinGW clang) | Per-thread depth passed in the trampoline |
| Stack allocation for loop sites with copies | The slot is reused each iteration; copies would need per-iteration liveness | Only if a benchmark needs it |
