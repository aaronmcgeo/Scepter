# Phase 3, M5: the standard library

Code: `stdlib/std/*.scep` (the modules), `stdlib/intrinsics.txt` (the intrinsic table),
`prototype/scepter_proto/intrinsics.py` and `sct_i_*` in `runtime/scepter_rt.c` (their two
implementations), `SCT_DEFINE_LIST_METHODS` and `SCT_DEFINE_DICT` in `runtime/scepter_rt.h`. Tests:
`tests/stdlib/` (made by `tools/make_stdlib_tests.py`). Docs: docs/stdlib/.

## What it does

Scepter programs can now split and join text, parse numbers, read files and standard input, use
dicts and sets, sort lists, draw random numbers and time things, with the same output in the
interpreter and in compiled programs.

## How it works

1. **Most of it is Scepter.** `std.string.split` is a loop in Scepter over two intrinsics: "find
   these bytes from here" and "slice these bytes". PCG32 is Scepter too, with 64-bit arithmetic
   done in 32-bit halves because Scepter checks for overflow.
2. **Intrinsics are a narrow door.** One table lists them; both checkers read it. Their arguments
   are only numbers, bool and str, so the C runtime never needs to know a program's own types.
3. **Generic containers live in the compiler.** Without generics, `xs.sort()` and `dict[K, V]`
   cannot be written in Scepter, so they are built in like `append`: the checker knows their
   signatures, the SIR has `ListMethod` / `MapGet` / `MapSet` / `MapMethod`, and the C backend
   instantiates a macro per element type.
4. **The prototype stays the reference.** Every function was written twice (Python and C) and the
   tests run both. Differential tests over thousands of random floats caught MinGW's printf and
   strtod rounding differently from Python, so the runtime now converts floats exactly itself.

## Key ideas

- **Push the hard parts down to one small, well-tested core.** Byte search and slicing are
  intrinsics; everything built on them is ordinary Scepter that both backends run the same way.
- **Determinism is a feature.** Dicts keep insertion order, sort is stable, the random generator
  is seeded: the same program prints the same thing everywhere, which is what makes the tests
  meaningful.
- **Trust, then verify the platform.** `printf("%.2f")` is "obviously correct" until you compare
  3000 random values with another implementation.

## Three things to try changing

1. Add `std.string.title(s)` (capitalize each word) in Scepter, with a test in
   `tools/make_stdlib_tests.py`.
2. Add `dict.pop(k) -> Option[V]`: where do the checker (both), the SIR lowering and the C codegen
   need a line?
3. Time `tests/stdlib/16_word_count.scep` on a large text file and find the hottest line with a
   profiler.
