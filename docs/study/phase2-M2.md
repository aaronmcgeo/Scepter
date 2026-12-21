# Phase 2, M2: the Rust type checker

Code: [compiler/scepter-sema](../../compiler/scepter-sema/src): `types.rs` (the `Type` enum),
`suggest.rs` ("did you mean"), `checker.rs` (everything else).
Tests: `compiler/scepter-sema/tests/` (`checker.rs`, `corpus.rs`, `robustness.rs`) and
`tools/frontend_diff.py`.

## What it does

`check(&module)` returns either the list of E03xx/E04xx diagnostics, or a `Checked` value. `Checked`
holds what the next stage needs: the type of every expression (indexed by `ExprId`), the structs,
enums, functions and constants with their types, and three tables saying how each name, call and
attribute was resolved (a local or a constant? a user function, a built-in, a method, an enum
variant?). The tree itself is never changed.

`scepter check "<file>" --dump-types` prints `line:col  source text  : type` for every expression.

## How it works

1. **Three passes**, as in the prototype: *declare* every global name (so order does not matter),
   *resolve* the written types into `Type` values, then *check* every body.
2. **Bidirectional inference.** `infer(expr, expected)` types an expression and may be told what type
   is wanted. That hint is what makes `1` an `f64` in `x: f64 = 1`, `[]` a `list[i64]`, and `Nothing`
   an `Option[str]`. The hint is only a hint: the caller still compares the result.
3. **`Type::Error` suppresses follow-ups.** A broken expression gets the error type, which equals
   everything, so one mistake gives one message.
4. **Literals adapt.** `literal_like` says whether an expression is a plain number; in `a + 1` the `1`
   takes the type of `a`, and in `1 + a` the order of inference is swapped so that it does too.
5. **`match`** collects which variants the cases cover. `Option` and `Result` count as enums with
   fixed variants. A `bool` needs both values; numbers and strings need a `case _:`. The "every path
   returns" analysis ignores match exhaustiveness on purpose, so a forgotten case is reported once.
6. **"Did you mean" is `difflib`, ported.** `suggest.rs` reproduces Python's
   `SequenceMatcher.ratio()` including how it breaks ties, because the two compilers must suggest the
   same word. That is the kind of detail a port hides.
7. **The tables for lowering.** The checker already decides what `f(x)` is, so it writes the answer
   down (`CallKind`, `AttrKind`, `NameKind`); the lowering to SIR reads it instead of redoing scope
   lookups.

## How it is tested

- 37 focused tests (`tests/checker.rs`), one rule each.
- **The corpus:** 348 programs harvested from the prototype's tests, plus the 20 examples. The
  prototype's output for each is stored in `tests/corpus/expected_check.txt`; the Rust test requires
  the same text, diagnostics included.
- **Fuzzing against the prototype:** `tools/frontend_diff.py --fuzz N` mutates corpus programs and
  compares `scepter check` with `python -m scepter_proto check`. 2,300+ programs, 38 different
  outcomes (E0101 to E0414), no disagreement.
- 300 seeded byte-flip programs must never panic.
- The porting itself found one bug in the prototype (a constant could be called as a function).

## Key ideas

- **Hints flow down, types flow up.** That one trick replaces most of what other languages do with
  global type inference.
- **Keep the error type.** It is what turns a pile of cascading errors into a readable report.
- **A reference implementation is a test oracle.** Do not trust a port; diff it.

## Three things to try changing

1. Make `/` work on integers (result `f64`). Which checks change, which tests fail, and what does
   `frontend_diff.py` tell you until the prototype changes too?
2. Allow `x = []` when a later `x.append(1)` shows the type. Why is this much harder than the
   expected-type approach?
3. Print the type of every expression with `--dump-types` for example 19. Find an expression whose
   type came from a hint and not from its own contents.
