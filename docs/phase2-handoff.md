# Phase 2 handoff

Written at the end of Phase 1 (2026-12-21). Phase 2 is the Stage 0 compiler: a Rust program that
reads Scepter v0 and produces C, which a C compiler turns into a native program (ROADMAP.md).

Everything below refers to the frozen spec, `docs/syntax-spec-v0.md`, the decision log
`docs/decisions.md` (DQ-01 to DQ-30), and the Python prototype in `prototype/`.

## 1. What is decided, and what the Rust compiler must do for it

| Area (spec section) | What the Rust compiler must do |
| --- | --- |
| Lexer (Indentation rules, Numbers, Strings, Comments, Line continuation, Keywords) | Same algorithm as `prototype/scepter_proto/lexer.py`: an indentation stack, a bracket stack (no NEWLINE/INDENT/DEDENT inside brackets), longest-match operators, numbers with `_` and suffixes, one-line strings with `\n \t \\ \" \0` and raw strings. Tabs in indentation are an error. Same E01xx codes. Keep a span (line, column, offsets) on every token. |
| Parser (Grammar, Precedence) | Recursive descent for statements; **Pratt parsing** is recommended for the expression levels (the prototype uses one method per level). Same grammar and the same 15 precedence levels. Rewrite `x \|> f(y)` into `f(x, y)` while parsing. Recover at statement boundaries and report several errors. Same E02xx codes. |
| Names and scopes (Variables and scope) | Functions, structs, enums and constants are global and order-independent. Locals are declared by first assignment, live to the end of their block, and may not shadow an outer name. Same E03xx codes. |
| Types (Types, Numeric rules) | `i8..u64`, `f32`, `f64`, `bool`, `str`, `None`, `list[T]`, `Option[T]`, `Result[T, E]`, structs, enums, `Tensor[...]` annotations. **No implicit conversions.** Unsuffixed literals take the expected type. `/` is float-only, `//` floors, `%` takes the divisor's sign. |
| Checker (all of the above) | **Bidirectional inference** (`infer(expr, expected)`) exactly as in `checker.py`: it is what types `[]`, `Nothing`, `Ok(..)` and literals. Exhaustiveness for enum, `Option`, `Result` and `bool` matches. "Every path returns" analysis. Annotate every expression with its type for the code generator. Same E04xx codes, "did you mean" suggestions, and the multi-error behaviour (an error type that suppresses follow-ups). |
| Data (Structs and methods, Enums and match, Lists, Option/Result) | Structs: fields with defaults, positional or keyword construction, methods with `self`. Enums with payloads and `match` with literal, variant, wildcard and binding patterns. Lists: `append`, indexing with bounds checks. |
| Built-ins | `print`, `str`, `len`, `abs`, `min`, `max`, `sqrt`, numeric conversions, `range` (in `for` only). |
| AI syntax (AI syntax section) | Parse and check `Tensor[dtype, dims...]`, `model`, `grad(f)`, `par for`, `comptime`, `@`. In Stage 0 these compile to "not implemented" (E0506) or to sequential code, as in the prototype. |
| Diagnostics (error showcase) | The same shape: code, `file:line:col`, source line with `^^^`, label, optional help. Keep the registry in the spec as the single list of codes. |

## 2. Deferred questions, with a target phase

| Question | Deferred to |
| --- | --- |
| DQ-21 user-defined generics | Phase 2, late (needed before Orb) |
| DQ-29 modules and imports | Phase 2 |
| `?` operator, doc comments, f-strings | Phase 2 or later |
| First-class functions and closures | Phase 2 (needed for `grad` and callbacks) |
| Tensor values, Orb, real `grad`, `model` semantics | Phase 3 onward |
| Real `par for` parallelism, real `comptime` | Phase 4 onward |
| The memory model for structs, enums and lists (Atom Economy) | **Phase 2, first**: see section 4 |
| Integer overflow behaviour in release builds | Phase 2 |

## 3. Lessons from the prototype

**What was hard to parse**
- Indentation together with brackets. The fix was small (a bracket stack beside the indent stack),
  but the order of checks matters: skip blank and comment lines *before* measuring indentation.
- A lone name in a `case` (`Nothing`, `Empty`, or a new variable?). Only the matched type can
  decide, so the parser keeps a `NamePat` and the checker resolves it.
- Telling a keyword argument `name=value` from an expression needs one extra token of look-ahead.

**What was hard to check**
- Literals. `1` must be `i64`, `f64`, or `u8` depending on its surroundings, and `-128i8` must fit
  although `128` does not. Passing the expected type down solved all of it.
- Not reporting follow-up errors. An `ERROR` type that matches everything fixed most of it; a few
  cases (constructor with a bad field, empty list under a bad annotation) needed extra guards.
- "Does this function always return?" had to ignore a non-exhaustive `match` to avoid reporting the
  same mistake twice.

**What was hard to explain / specify**
- Reference versus value semantics. `q = p` for a struct aliases it. Fine in a prototype; in a
  compiler it decides where memory lives.
- Printing floats: the spec had to pin down "Python's shortest round-trip format".
- Scoping rules ("no shadowing", block scope) were easy to implement and are the part users will
  trip over most; the error message for E0302 explains it.

**What worked well**
- Golden tests in `examples/` with `# expect` lines. They are language-level tests and can be reused
  unchanged for the Rust compiler.
- Spans on every token and node from day one, so every error could underline exact characters.
- One `Diagnostic` data type, rendered in one place.

## 4. Recommended order of work for Phase 2

1. **Decide the memory model on paper first** (Atom Economy) for structs, enums and lists: who owns,
   when memory is freed, what `q = p` means. Write the decision in `docs/decisions.md`. Code
   generation for data types depends on it; arithmetic and functions do not.
2. **Rust workspace and a `diagnostics` crate**: `Span`, `Source`, `Diagnostic`, the renderer.
   Port `test_diagnostics.py` to it.
3. **Lexer**, ported test by test from `test_lexer.py`.
4. **Parser and AST**, from `test_parser.py` and the grammar. Check that all 20 examples parse.
5. **Checker**, from `test_checker.py`. Check that examples 16 to 18 give their exact codes.
6. **C backend, in slices**, running `examples/` through `tools/scep_test.py` against the real
   binary: first examples 01 to 09 (numbers, control flow, functions, strings), then lists (10, 15),
   then structs and methods (11, 12, 19), then enums and match (13), then Option/Result (14).
7. **A small runtime library in C**: `print` with Python-style float formatting, string
   concatenation, list growth, bounds and overflow checks that report E05xx and exit with 70.
8. **Differential testing**: run the prototype and the compiled program on every example (and on
   generated programs) and compare outputs. The prototype stays the reference until self-hosting.
9. Then the deferred items in section 2, starting with first-class functions and generics.

## 5. How the prototype maps to the compiler's C output (sketch)

| Scepter | C |
| --- | --- |
| `i8`..`u64`, `f32`, `f64`, `bool` | `int8_t`..`uint64_t`, `float`, `double`, `bool` |
| `str` | a pointer and a length (UTF-8), immutable |
| `list[T]` | a struct with pointer, length and capacity |
| struct | a C struct; values are handled by pointer (reference semantics) |
| enum, `Option`, `Result` | a tag plus a union of payloads |
| `match` | a `switch` on the tag |
| method | a function with `self` as the first parameter |
| checked arithmetic | `__builtin_add_overflow` and friends, reporting E0503 |
| bounds and zero checks | explicit tests that report E0502 and E0501 |
