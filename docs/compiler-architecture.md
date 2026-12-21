# Compiler architecture (Stage 0, v0.1)

`scepter` is a Rust program that reads one `.sct` file, checks it, lowers it to an intermediate
form (SIR), writes C11, and calls a C compiler. The Python prototype in `prototype/` is the reference:
for every program both must print the same bytes and exit with the same code.

## Pipeline

```text
source text
  -> lex          scepter-syntax/lexer.rs     tokens with INDENT/DEDENT          E01xx
  -> parse        scepter-syntax/parser.rs    AST (every node has a Span)        E02xx
  -> check        scepter-sema/checker.rs     types + resolution tables          E03xx, E04xx
  -> lower        scepter-ir/lower.rs         SIR: basic blocks on typed locals
  -> validate     scepter-ir/validate.rs      (after lowering and after every pass)
  -> passes       scepter-ir/passes.rs        fold, dead blocks, merge, unused
  -> emit C       scepter-codegen-c/emit.rs   one C11 file + runtime/scepter_rt.{h,c}
  -> cc           scepter-driver/build.rs     clang / gcc / zig cc, cached by content hash
  -> run                                      run-time errors E05xx, exit code 70
```

Debug dumps: `scepter check F --dump-tokens | --dump-ast | --dump-types | --dump-sir`, and
`scepter emit-c F`.

## The crates

| Crate | Job |
| --- | --- |
| `scepter-syntax` | `Source` and `Span` (character offsets), `Diagnostic` and its renderer, tokens, the indentation-aware lexer, the Pratt/recursive-descent parser, the AST, and dumps that match the prototype's byte for byte |
| `scepter-sema` | `Type`, the three-pass checker (declare, resolve, check) with bidirectional inference, match exhaustiveness, "did you mean" (a port of Python's `difflib`), and the `Checked` tables: the type of every expression and how each call, name and attribute resolved |
| `scepter-ir` | SIR data types and text form, the lowering, the validator (ids, types, definite assignment), the passes |
| `scepter-codegen-c` | C types and layouts, the C emitter, the embedded runtime |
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
`-O3 -march=native -fwrapv`), `--unchecked` (`-DSCT_UNCHECKED`). See docs/decisions.md for the policy.

## Memory

v0.1 uses an **arena**: every struct, list buffer and string is bump-allocated and nothing is freed
until the program exits. It is simple and fast, and fine for short programs and benchmarks, but a long
loop that allocates grows memory without bound. **This is temporary. Phase 3 replaces it with Atom
Economy** (inferred lifetimes, stack allocation, reuse in place, reference counting, per-step arenas).
Lists that grow while they are the newest allocation are extended in place.

## Testing

- Unit and snapshot tests in every crate (tokens, AST, SIR, generated C; insta).
- `tools/frontend_diff.py`: tokens, AST and checker output against the prototype on all programs and
  hundreds of mutated ones.
- `tools/sct_test.py --backend both`: 95 programs (examples and `tests/conformance/`) on both backends,
  same stdout, stderr and exit code; also `--release`.
- `tools/run_diff.py`: every runnable program of the prototype's tests (`tests/corpus/`), plus fuzzing.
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
