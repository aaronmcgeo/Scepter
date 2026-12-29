# Compiler architecture (Stage 0, v0.4)

`scepter` is a Rust program that reads a `.scep` file and the modules it imports, checks them, lowers
them to an intermediate form (SIR), adds reference counting, writes LLVM IR (or C11), and calls
clang (or another C compiler). The Python prototype in `prototype/` is the reference:
for every program both must print the same bytes and exit with the same code.

## Pipeline

```text
source text
  -> lex          scepter-syntax/lexer.rs     tokens with INDENT/DEDENT          E01xx
  -> parse        scepter-syntax/parser.rs    AST (every node has a Span)        E02xx
  -> load         scepter-syntax/modules.rs   imports merged, names qualified    E0306-E0308
  -> check        scepter-sema/checker.rs     types + resolution tables          E03xx, E04xx
  -> lower        scepter-ir/lower.rs         SIR: basic blocks on typed locals
  -> validate     scepter-ir/validate.rs      (after lowering and after every pass)
  -> optimize     scepter-vizier              simplify, grad, inline, fuse, reference counting, loops
  -> emit         scepter-codegen-llvm        prog.ll + helpers.c   (--backend llvm, default with clang)
                  scepter-codegen-c           prog.c                (--backend c)
                  kernels.c                   fused tensor kernels, as C and as SPIR-V for GPUs
  -> cc           scepter-driver/build.rs     clang (LTO in release) / gcc / zig cc, cached by hash
  -> run                                      run-time errors E05xx, exit code 70
```

Debug dumps: `scepter check F --dump-tokens | --dump-ast | --dump-types | --dump-sir`,
`scepter emit-c F` and `scepter emit-llvm F`. The standard library (`stdlib/std/`) is built into the
compiler (`scepter-syntax/src/stdlib.rs`).

## The crates

| Crate | Job |
| --- | --- |
| `scepter-syntax` | `Source` and `Span` (character offsets), `Diagnostic` and its renderer, tokens, the indentation-aware lexer, the Pratt/recursive-descent parser, the AST, and dumps that match the prototype's byte for byte |
| `scepter-sema` | `Type`, the three-pass checker (declare, resolve, check) with bidirectional inference, match exhaustiveness, "did you mean" (a port of Python's `difflib`), and the `Checked` tables: the type of every expression and how each call, name and attribute resolved |
| `scepter-ir` | SIR data types and text form, the lowering, the validator (ids, types, definite assignment) |
| `scepter-vizier` | the optimizer: `grad`, fusion, reference counting, loops, and compute shaders ([vizier.md](vizier.md), [gpu.md](gpu.md)) |
| `scepter-codegen-c` | C types and layouts, the C emitter, the embedded runtime, and `Helpers` (the C half of an LLVM build) |
| `scepter-codegen-llvm` | SIR to textual LLVM IR, the layout of values in memory |
| `scepter-lsp` | the language server: the same front end behind the Language Server Protocol ([lsp.md](lsp.md)) |
| `scepter-driver` | the `scepter` command, C compiler detection, the build cache, running the program |

## SIR

A function is a list of basic blocks. A block is straight-line instructions on numbered locals and
one terminator: `jump`, `branch`, `switch` (on an enum tag), `return`, `trap` (a run-time error) or
`unreachable`. Every local has a checker `Type`. Lowering removes all structure: `if`, `while`, `for`,
`match`, `and`, `or` and `?:` become blocks; methods become functions taking `self` first; `x |> f(y)`
was already rewritten by the parser. Instructions that can fail carry the `Span` their error points
at. Evaluation order is the prototype's (for `t = v` the value is evaluated before the target's parts).

## C mapping

| Scepter | C |
| --- | --- |
| `i8`..`u64`, `f32`, `f64`, `bool` | `int8_t`..`uint64_t`, `float`, `double`, `bool` |
| `str` | `sct_str { const char *ptr; int64_t len; }`, UTF-8, immutable |
| `None` | `sct_none` (a byte, always 0); functions returning None are `void` |
| `list[T]` | `sct_l_T *`, pointing to `{T *data; int64_t len; int64_t cap}` |
| struct `P` | `sct_s_P *`, pointing into the arena (reference semantics) |
| enum `E`, `Option[T]`, `Result[T, E]` | `sct_e_E`, `sct_o_T`, `sct_r_T_E`: `{int32_t tag; union {...} u}` by value; a recursive payload is stored through a pointer |
| function / method | `sct_f_name`, `sct_m_Struct_method` |
| constant | `sct_g_NAME` (`static const` if a literal, else set by a start-up function) |
| block | a label `bN:`; jumps are `goto` |

Built-in generic types are monomorphized: each `list[T]`, `Option[T]`, `Result[T, E]` that occurs gets
its own C type and functions (`SCT_DEFINE_LIST`) and, if printed, its own formatter.

## The runtime (`runtime/`)

`scepter_rt.h` holds the hot parts as `static inline`: checked integer arithmetic per type (macros that
call `__builtin_*_overflow` in debug builds and wrap in release builds), Python's `//` and `%` rules,
list access with bounds checks, the bump allocator. `scepter_rt.c` holds the cold parts: error messages
in the compiler's format (`sct_panic`, exit 70), Python-style float printing, string helpers, and the
release-build stack-overflow handler. The compiler embeds both files (`include_str!`) and writes them
next to the generated C, so an installed `scepter` needs nothing else.

Build modes are only `-D` flags on the same C file: debug (default), `--release` (`-DSCT_RELEASE`,
`-O3 -march=native -fwrapv`), `--overflow-checks` (`-DSCT_OVERFLOW_CHECKS`, [overflow.md](overflow.md)), `--unchecked` (`-DSCT_UNCHECKED`). See docs/decisions.md for the policy.

Programs with tensors are also linked with the files of `runtime/tensor/` and with `kernels.c`, the program's own fused loops.
They are always optimized, take no part in link-time optimization, and each is compiled once and kept in
`rt-<hash>/` in the cache; several are compiled at the same time. With `--portable` the files with kernels (`sct_kernels.c`,
`sct_quant.c`, `kernels.c`) are compiled once for each level of processors, with `-DSCT_LEVEL=<name>` as an ending on every
name (`sct_level.h`); `sct_dispatch.c` chooses when the program starts. docs/tuning.md.

The cache (`cache.rs`) is one folder for the user: `%LOCALAPPDATA%\Scepter\cache` on Windows, `~/Library/Caches/Scepter` on a Mac, `~/.cache/scepter` elsewhere (or below
`XDG_CACHE_HOME`). `SCEPTER_CACHE` chooses another one. Nothing is written next to the source, except what `scepter build` is asked for. It can be deleted at any time. What was not used for
30 days goes by itself, and the oldest too when it is larger than 2 GB (`SCEPTER_CACHE_MB`).

| | |
| --- | --- |
| `scepter cache info` | where it is, how large, how many programs |
| `scepter clean` | deletes all builds, and says how much that was; what `scepter tune --evolve` found stays |
| `scepter clean --project [folder]` | only programs built from files in this folder; one that a file elsewhere has too stays |
| `scepter clean --legacy [folder]` | deletes `.scepter-build` folders, which v0.4 left next to programs |

An entry is found by a hash of the generated code, the runtime, the versions of Scepter and of the C compiler, all flags, and what the processor can do. Things are only deleted in a folder that has the mark of a cache (`CACHEDIR.TAG`), which Scepter puts into folders of its own, and there only what has the
name of something that Scepter makes. If `SCEPTER_CACHE` is a folder with other files, it is used, but never tidied up. There are no locks: every compiler
builds in a folder of its own inside the entry and gives the program its final name in one step at the end. If two build the same at once, both work. What an interrupted compiler leaves there is
deleted a day later.

## Memory

v0.2 has precise reference counting with the Atom Economy optimizations and a cycle collector; see
docs/memory-model.md. Every heap object starts with `sct_obj` (count, flags, size class, type
descriptor); `insert_rc` adds `dup`/`drop`/`move` to SIR and `atom_economy` removes most of them.

## The LLVM back end (P3-M6)

An LLVM build is two files compiled together with the runtime by one clang:

- `prog.ll` (`scepter-codegen-llvm`): all control flow, calls, scalar arithmetic (with the debug
  build's overflow checks through `llvm.*.with.overflow`), comparisons, float division checks,
  struct fields, list items with bounds checks, `range` loops, call-depth counting and reference
  counts. Every SIR local is an `alloca` with the exact C size and alignment; LLVM's mem2reg/SROA
  turn the scalar ones back into registers.
- `helpers.c` (`scepter_codegen_c::Helpers`): the type declarations, location records and constants,
  and one C function per remaining instruction (printing, strings, enum values, list and dict
  methods, conversions, `**`, `//` and `%`, intrinsics), generated by the C back end's own code for
  that instruction, so the two back ends share one definition of each instruction. Helpers take
  pointers to locals only: no struct crosses the boundary by value, so the IR never has to follow the
  C calling convention for aggregates. The file `_Static_assert`s every size and offset the IR uses.

Release builds link with `-flto -fuse-ld=lld` when `ld.lld` is there, so the helpers are inlined
into the IR's functions; every IR function carries the `target-cpu`/`target-features` that clang
uses at `-march=native` (asked once per build), since LLVM does not inline a helper into a function
with fewer CPU features. The module carries the target triple that `clang -dumpmachine` reports.
`tools/backend_diff.py` requires byte-identical output from both back ends on every program, in
debug and release. Not done: aliasing metadata (`noalias` only where proven, DQ-33: nothing is
proven yet) and debug info (`-g` covers the helpers only).

## `par for` (P3-M7)

The race checker runs after type checking (`scepter-sema/src/race.rs`, a port of the prototype's
`race.py`): per-function summaries (does it do I/O, which parameters can it change), then a taint
walk of each `par for` body (E0415, E0416). The lowering outlines a `par for` over `range` into a
function `__par<k>(lo, hi, captured...)` marked `par_body`, and the loop into one call of it, so
every SIR pass sees an ordinary call. Both back ends turn that call into
`sct_par_for(trampoline, env, lo, hi)` (env: pointers to the caller's captured locals); the runtime's
pool runs chunks of the range on one thread per core. See docs/memory-model.md, "Threads".

## Testing

- Unit and snapshot tests in every crate (tokens, AST, SIR, generated C; insta).
- `tools/frontend_diff.py`: tokens, AST and checker output against the prototype on all programs and
  hundreds of mutated ones.
- `tools/scep_test.py --backend both`: all programs (examples and `tests/conformance/`) on both backends,
  same stdout, stderr and exit code; also `--release`.
- `tools/run_diff.py`: every runnable program of the prototype's tests (`tests/corpus/`), plus fuzzing.
- `tools/rc_fuzz.py`: random programs that share and mutate lists, structs, dicts and cycles;
  leak-free and identical to the prototype (debug, release, both back ends, under the sanitizers).
- `tools/backend_diff.py`: C back end vs LLVM back end, byte for byte.
- `tests/memory/`, `tests/stdlib/`, `tests/modules/`: run like the conformance programs.
- Robustness: seeded byte flips must never crash the front end; nesting is limited (E0210); the
  compiler runs on a 256 MB stack thread.

## How to add a feature end to end

1. Decide it (docs/decisions.md) and write it in docs/syntax-spec-v0.md.
2. Add it to the prototype (lexer, parser, checker, interpreter) with tests: it is the reference.
3. Port each stage: tokens/parser in `scepter-syntax`, rules in `scepter-sema/checker.rs` (record any
   resolution the lowering needs in `Checked`), an instruction or a lowering in `scepter-ir`, its C in
   `scepter-codegen-c/emit.rs` and helpers in `runtime/`.
4. Add a program to `tools/make_conformance.py`, regenerate, and run `python tasks.py conformance`:
   both backends must agree. Accept snapshot changes with `INSTA_UPDATE=always` after reading them.
