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
| DQ-07 | Functions: `def` (Python) or `fn`? Return-type syntax `-> T`? Is a return type required? | open | | |
| DQ-08 | Variables: is `x = 5` a declaration? Declaration vs reassignment rules; shadowing; need a `let`/`var` keyword? | open | | |
| DQ-09 | Mutability: everything mutable, immutable by default with `mut`/`var`, or `const` for constants? | open | | |
| DQ-10 | Operators: the full set, including `//`, `%`, `**`, `@` (matmul), `\|>` (pipe), bitwise ops; `and`/`or`/`not` words (Python) vs `&&`/`\|\|`/`!`. | open | | |
| DQ-11 | Precedence table and associativity, including `**` vs unary minus and where `\|>` sits. | open | | Depends on DQ-10. |
| DQ-12 | Loops: `for x in range(a, b)` vs `for x in a..b`; `while`; `break`/`continue`; `for` over lists. | open | | |
| DQ-13 | Is `if` an expression (`y = a if c else b` or `y = if c: a else: b`) or only a statement? | open | | |

## Batch C: before M4 (types and data)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-14 | Primitive types in v0: `i8` to `i64`, `u8` to `u64`, `f32`, `f64`, `bool`, `str`; is `int` an alias for `i64`? | open | | |
| DQ-15 | Type annotation syntax: `x: i64 = 5`; where inference is allowed (locals only?); are annotations required on function parameters? | open | | |
| DQ-16 | Structs: `struct Point:` with typed fields; construction syntax (`Point(x=1.0, y=2.0)`?); default values? | open | | |
| DQ-17 | Methods: defined inside the struct (Python style) or in a separate `impl` block (Rust style)? `self` explicit? | open | | |
| DQ-18 | Enums and `match`: syntax, payloads (`Some(x)`), exhaustiveness rule, the `_` wildcard. | open | | |
| DQ-19 | Lists and arrays in v0: `list[i64]` (growable), fixed arrays `[i64; 4]`? Literal syntax. | open | | |
| DQ-20 | Optional values and errors: `T \| None` / `Option[T]`; `Result[T, E]` plus a `?`-style operator, or exceptions? | open | | |
| DQ-21 | Generics syntax: `def max[T](a: T, b: T) -> T` (Python 3.12 style) vs `<T>`. | open | | |

## Batch D: before M5 (type checking)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-22 | Numeric conversions: implicit widening (`i32` to `i64`) or always explicit casts? Cast syntax (`i64(x)`, `x as i64`)? | open | | |
| DQ-23 | Mixing ints and floats in arithmetic: error or promotion? | open | | |
| DQ-24 | Truthiness: only `bool` in conditions (strict) or Python-style truthy values? | open | | |
| DQ-25 | Error-message tone and the policy on "did you mean" suggestions. | open | | |

## Batch E: syntax only (parse and spec in v0; semantics deferred)

| ID | Question | Status | Decided in | Notes |
| --- | --- | --- | --- | --- |
| DQ-26 | Tensor type syntax: `Tensor[f32, B, 784]`; named dims vs literal dims; how dims are declared. | open | | |
| DQ-27 | `grad(f)` and `model` blocks: syntax only, so it's reserved and parseable. | open | | |
| DQ-28 | `par for` and `comptime` blocks: syntax only. | open | | |
| DQ-29 | Modules and imports: `import x`, `from x import y`; file = module? | open | | May be deferred to Phase 2. |
| DQ-30 | Entry point: `def main()` required, or top-level statements allowed? | open | | |
