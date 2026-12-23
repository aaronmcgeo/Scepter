# Phase 3, M1: modules

Code: `prototype/scepter_proto/modules.py` and `compiler/scepter-syntax/src/modules.rs` (the same design
twice), the `import` rules in both parsers, `compiler/scepter-driver/src/stdlib.rs`. Tests:
`tests/modules/` (both backends), `compiler/scepter-syntax/tests/modules.rs`.

## What it does

`import geo.points` loads `geo/points.scep` next to the main file; `from geo.points import Point` brings
a name in. `std.*` modules come from the standard library, which is built into the compiler.

## How it works

1. **Load, depth first.** Parse the main file; for every import, find the file, parse it, load its
   imports, and remember the order (dependencies first). A module already on the current chain means
   a cycle: E0307. A missing file is E0306.
2. **Qualify.** In module `geo.points`, `Point` becomes `geo.points.Point`, both where it is defined and
   where it is used. `geo.points.origin` written as attributes collapses into one name. A name that
   the function assigns to is a local and is left alone (Python's rule).
3. **Merge.** All modules become one program. The checker, the SIR and the C backend see ordinary
   names that happen to contain dots; C names turn `.` into `__`.
4. **One number line for spans.** Each file is lexed on its own and its offsets are shifted by a base,
   so a span says which file it is in; the source map finds it for the error message.

## Key ideas

- **Solve a problem at the earliest stage that can.** Modules are a naming problem; once names are
  unique, every later stage is unchanged.
- **Keep both implementations the same algorithm.** The prototype and the compiler must print the same
  bytes, so they share the design, down to the order errors are found in.

## Three things to try changing

1. Add `import a.b as c`: where would the alias live (the parser, then the qualifier's table)?
2. Allow import cycles between modules that only define types. What would the loader need?
3. Print a warning for an import that is never used.
