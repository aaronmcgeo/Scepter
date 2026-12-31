# Design questions

The Phase 1 queue (from Appendix 1 of PHASE1_PROMPT.md). Aaron decides every one, through `/design`.
A decision goes into `docs/decisions.md` (`/decision`) and the spec (`/spec`). Python syntax is the
default starting point for several questions; deviations need a reason.

Status: `open`, `decided` or `deferred` (with a reason and a target phase in Notes).
Each batch must be decided before the milestone that needs it starts.

New questions found during coding get the next ID and go into the right batch.

## Batch A: before M1 (lexical structure)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-01 | Indentation: spaces only (tabs = error)? Indent width fixed at 4 or any consistent width? | decided | decisions.md, 2026-12-20 | Spaces only (tab = error) and any consistent width. A formatter may enforce 4 later. |
| DQ-02 | Comments: `#` line comments only? Doc comments (`##` or docstrings)? | decided | decisions.md, 2026-12-21 | `#` only. Doc comments deferred to Phase 2 or later (`##` is just a comment for now). |
| DQ-03 | Number literals: `1_000_000`, hex, binary, `1e-3`; integer default type (`i64`?) and float default (`f64`?); literal suffixes (`10u8`, `1.0f32`)? | decided | decisions.md, 2026-12-21 | Suffixes yes. The exact suffix list follows DQ-14 (primitive types); defaults `i64` and `f64` may be revisited there. |
| DQ-04 | Strings: quote styles, escapes, raw strings, f-strings / interpolation in v0 or later? | decided | decisions.md, 2026-12-21 | Double quotes only, small escape set, raw strings. Interpolation deferred (after v0; revisit in Phase 2 or later). |
| DQ-05 | Line continuation: implicit inside brackets only (like Python), or also `\`? | decided | decisions.md, 2026-12-21 | Brackets only, no backslash. Autonomous-mode default (the recommended option). |
| DQ-06 | Reserved keyword list for v0, including future ones reserved now (for example `comptime`, `par`, `model`, `grad`, `unsafe`). | decided | decisions.md, 2026-12-21 | Active keywords listed in the spec; reserved list rejects names we may need later. `grad`, `self`, `Some`, `Ok` etc. are ordinary names, not keywords. |

## Batch B: before M2 (expressions and statements)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-07 | Functions: `def` (Python) or `fn`? Return-type syntax `-> T`? Is a return type required? | decided | decisions.md, 2026-12-21 | `def`, typed parameters, optional return type (default None). |
| DQ-08 | Variables: is `x = 5` a declaration? Declaration vs reassignment rules; shadowing; need a `let`/`var` keyword? | decided | decisions.md, 2026-12-21 | Declare by first assignment; block scope; no shadowing. |
| DQ-09 | Mutability: everything mutable, immutable by default with `mut`/`var`, or `const` for constants? | decided | decisions.md, 2026-12-21 | Everything mutable except module constants. |
| DQ-10 | Operators: the full set, including `//`, `%`, `**`, `@` (matmul), `\|>` (pipe), bitwise ops; `and`/`or`/`not` words (Python) vs `&&`/`\|\|`/`!`. | decided | decisions.md, 2026-12-21 | Python operators, words for logic, `\|>` and `@` added; `/` floats only. |
| DQ-11 | Precedence table and associativity, including `**` vs unary minus and where `\|>` sits. | decided | decisions.md, 2026-12-21 | Python's table, with `\|>` lowest; comparisons do not chain. |
| DQ-12 | Loops: `for x in range(a, b)` vs `for x in a..b`; `while`; `break`/`continue`; `for` over lists. | decided | decisions.md, 2026-12-21 | Python loops; `range` only inside `for`. |
| DQ-13 | Is `if` an expression (`y = a if c else b` or `y = if c: a else: b`) or only a statement? | decided | decisions.md, 2026-12-21 | Statement + Python ternary. |

## Batch C: before M4 (types and data)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-14 | Primitive types in v0: `i8` to `i64`, `u8` to `u64`, `f32`, `f64`, `bool`, `str`; is `int` an alias for `i64`? | decided | decisions.md, 2026-12-21 | Fixed-width ints and floats; aliases int/float; overflow is an error. |
| DQ-15 | Type annotation syntax: `x: i64 = 5`; where inference is allowed (locals only?); are annotations required on function parameters? | decided | decisions.md, 2026-12-21 | Locals inferred; signatures explicit. |
| DQ-16 | Structs: `struct Point:` with typed fields; construction syntax (`Point(x=1.0, y=2.0)`?); default values? | decided | decisions.md, 2026-12-21 | Fields with defaults; positional or keyword construction; reference semantics. |
| DQ-17 | Methods: defined inside the struct (Python style) or in a separate `impl` block (Rust style)? `self` explicit? | decided | decisions.md, 2026-12-21 | Python-style methods in the body. |
| DQ-18 | Enums and `match`: syntax, payloads (`Some(x)`), exhaustiveness rule, the `_` wildcard. | decided | decisions.md, 2026-12-21 | Enums with payloads; flat patterns; exhaustiveness required. |
| DQ-19 | Lists and arrays in v0: `list[i64]` (growable), fixed arrays `[i64; 4]`? Literal syntax. | decided | decisions.md, 2026-12-21 | Growable lists, Python-like but no negative index. |
| DQ-20 | Optional values and errors: `T \| None` / `Option[T]`; `Result[T, E]` plus a `?`-style operator, or exceptions? | decided | decisions.md, 2026-12-21 | Option/Result enums; no exceptions; `?` deferred. |
| DQ-21 | Generics syntax: `def max[T](a: T, b: T) -> T` (Python 3.12 style) vs `<T>`. | deferred | decisions.md, 2026-12-21 | Deferred to Phase 2: user-defined generics. Only built-in generic types in v0. |

## Batch D: before M5 (type checking)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-22 | Numeric conversions: implicit widening (`i32` to `i64`) or always explicit casts? Cast syntax (`i64(x)`, `x as i64`)? | decided | decisions.md, 2026-12-21 | Explicit casts as calls; literals adapt to the expected type. |
| DQ-23 | Mixing ints and floats in arithmetic: error or promotion? | decided | decisions.md, 2026-12-21 | No mixed arithmetic. |
| DQ-24 | Truthiness: only `bool` in conditions (strict) or Python-style truthy values? | decided | decisions.md, 2026-12-21 | Strict bool conditions. |
| DQ-25 | Error-message tone and the policy on "did you mean" suggestions. | decided | decisions.md, 2026-12-21 | Short, specific; one confident suggestion. |

## Batch E: syntax only (parse and spec in v0; semantics deferred)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-26 | Tensor type syntax: `Tensor[f32, B, 784]`; named dims vs literal dims; how dims are declared. | decided | decisions.md, 2026-12-21 | Syntax only; semantics in later phases. |
| DQ-27 | `grad(f)` and `model` blocks: syntax only, so it's reserved and parseable. | decided | decisions.md, 2026-12-21 | Syntax and type rule only. |
| DQ-28 | `par for` and `comptime` blocks: syntax only. | decided | decisions.md, 2026-12-21 | Parsed; sequential semantics for now. |
| DQ-29 | Modules and imports: `import x`, `from x import y`; file = module? | decided | decisions.md, 2026-12-22 | Decided in Phase 3 as DQ-36. |
| DQ-30 | Entry point: `def main()` required, or top-level statements allowed? | decided | decisions.md, 2026-12-21 | Definitions only at top level; `main` required. Replaced by DQ-75 in v0.6. |
| DQ-31 | Value types vs heap types | decided | decisions.md, 2026-12-22 | Structs stay heap objects (reference semantics). |
| DQ-32 | Mutation semantics: shared references or copy-on-write | decided | decisions.md, 2026-12-22 | Shared references, as in Python. |
| DQ-33 | Aliasing rule | decided | decisions.md, 2026-12-22 | No assumptions about parameters; `noalias` only when proven. |
| DQ-34 | Cycle handling | decided | decisions.md, 2026-12-22 | Acyclicity analysis + trial deletion. |
| DQ-35 | Thread sharing and RC atomicity | decided | decisions.md, 2026-12-22 | Atomic counts only for shared objects. |
| DQ-36 | Module system | decided | decisions.md, 2026-12-22 | File = module; `import`, `from ... import`. |
| DQ-37 | SIMD vector type syntax | decided | decisions.md, 2026-12-22 | `vec[f32, 8]`. |
| DQ-38 | `par for` semantics | decided | decisions.md, 2026-12-22 | Independent iterations; E0415 for races. |
| DQ-39 | User-facing arenas | decided | decisions.md, 2026-12-22 | Decided in Phase 4 as DQ-59. |
| DQ-40 | Release-mode safety policy review | decided | decisions.md, 2026-12-22 | Phase 2 policy kept. |
| DQ-51 | Tensor type syntax and semantics | decided | decisions.md, 2026-12-22 | `Tensor[f32, B, 784]`, `*S` for any dimensions. |
| DQ-52 | Dynamic dimensions | decided | decisions.md, 2026-12-22 | `?`, checked where a type says more. |
| DQ-53 | Broadcasting | decided | decisions.md, 2026-12-22 | NumPy and PyTorch rules, at compile time. |
| DQ-54 | Tensor value semantics | decided | decisions.md, 2026-12-22 | Shared buffers, copy-on-write. |
| DQ-55 | `grad` API | decided | decisions.md, 2026-12-22 | `grad(f)`, `wrt=[...]`, `value_and_grad(f)`. |
| DQ-56 | Which functions are differentiable | decided | decisions.md, 2026-12-22 | Float code with control flow; no I/O. |
| DQ-57 | `model` blocks | decided | decisions.md, 2026-12-22 | Parameters are the tensors inside. |
| DQ-58 | Device placement | decided | decisions.md, 2026-12-22 | `orb.device`, `.to(...)`, CPU fallback. |
| DQ-59 | Step arenas | decided | decisions.md, 2026-12-22 | `with orb.step():`. |
| DQ-60 | Default dtype and precision | decided | decisions.md, 2026-12-22 | `f32`; reductions in a fixed order. |
| DQ-61 | Style of `scepter fmt` | decided | decisions.md, 2026-12-22 | Close to Black: 4 spaces, two blank lines around top-level items, 100 columns, trailing commas in multi-line brackets. |
| DQ-62 | Language server architecture | decided | decisions.md, 2026-12-22 | The compiler's own crates, `lsp-server` without async, results cached per file. |
| DQ-63 | Doc comments | decided | decisions.md, 2026-12-22 | `##` lines directly above an item are its documentation; `#` stays an ordinary comment. |
| DQ-64 | Where compiled GPU kernels are kept | decided | decisions.md, 2026-12-22 | `gpu/` in the cache, by operation, kind of shape and driver version. |
| DQ-65 | Benchmark policy | decided | decisions.md, 2026-12-22 | bench/history.md per release; a row more than 5% slower blocks a release until fixed or explained. |
| DQ-66 | What a comparison of vectors gives | decided | decisions.md, 2026-12-22 | A mask: whole-number lanes of the same width, all ones or zero. |
| DQ-67 | Source file extension | decided | decisions.md, 2026-12-24 | `.scep`; `.sct` with a warning until v0.6. |
| DQ-68 | Shape of the model API | decided | decisions.md, 2026-12-24 | `orb.llm.load(path)`, `.generate(...)`, `.chat(...)`. |
| DQ-69 | Quantized types in the language | decided | decisions.md, 2026-12-24 | Element types for storage; results are `f32`. |
| DQ-70 | Determinism of sampling | decided | decisions.md, 2026-12-24 | Seeded; greedy is always deterministic. |
| DQ-71 | References for benchmarks of language models | decided | decisions.md, 2026-12-24 | PyTorch and llama.cpp, versions recorded. |
| DQ-72 | Early exit | decided | decisions.md, 2026-12-24 | Opt-in, never in headline numbers. |
| DQ-74 | Item type of quantized tensors | decided | decisions.md, 2026-12-24 | One type, `packed`; the format is known at run time. |
| DQ-73 | What speculative decoding guarantees | decided | decisions.md, 2026-12-24 | Greedy: the same text. Sampling: the same distribution. |
| DQ-75 | Is `main` needed | decided | decisions.md, 2026-12-27 | No: top-level statements of the main file are the program; not both. Replaces DQ-30. |
| DQ-76 | How Python is used from Scepter | decided | decisions.md, 2026-12-27 | `from python import numpy as np`; the type `py`, explicit conversions out of it. |
| DQ-77 | What Python sees of a Scepter module | decided | decisions.md, 2026-12-27 | What has `@export`. |
| DQ-78 | `with` blocks | decided | decisions.md, 2026-12-27 | As in Python: `__enter__`, `__exit__` on every way out. |
| DQ-79 | Property tests | decided | decisions.md, 2026-12-27 | `@property_test`; values from the types, shrinking, `--replay`. |
| DQ-80 | Icons of Run and Debug in the extension | decided | decisions.md, 2026-12-27 | The usual triangle; the small scepter in the status bar and on files. |
| DQ-81 | How C libraries are imported | decided | decisions.md, 2026-12-31 | `from c import "x.h" as name`; clang reads the header. |
| DQ-82 | The file of a project | decided | decisions.md, 2026-12-31 | `[package]`, `[dependencies]`, `[c]`; `scepter.lock` with checksums. |
| DQ-83 | Names and versions of packages | decided | decisions.md, 2026-12-31 | The import name; semver; one version per program. |
| DQ-84 | Name of the type for whole numbers without a limit | decided | decisions.md, 2026-12-31 | `bigint`; every conversion is written down. |
| DQ-85 | Which debugger the editor uses | decided | decisions.md, 2026-12-31 | `lldb-dap` and DWARF everywhere; PDB where nothing else is there. |
| DQ-86 | Where the fast back end (copy and patch) is used | decided | decisions.md, 2026-12-31 | `scepter run` without `--release` only; everything else as before. |
| DQ-87 | How the incremental compiler keeps its results | decided | decisions.md, 2026-12-31 | Files named after a hash of what went in, in the cache of the user. |
| DQ-88 | How an error is written | decided | decisions.md, 2026-12-31 | Short first line, the place, what was meant, two lines before and after. |
