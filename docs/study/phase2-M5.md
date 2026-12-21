# Phase 2, M5: data in C (structs, enums, lists, strings, Option and Result)

Code: `compiler/scepter-codegen-c/src/ctypes.rs` (the type layer) and the data instructions in
`emit.rs`; the allocator and the string and list helpers in `runtime/`.
Tests: `tests/conformance/` programs 39 to 75 (aliasing, defaults, match, recursive enums ...).

## What it does

Everything that is not a number: `str`, `list[T]`, structs, enums with payloads, `Option[T]` and
`Result[T, E]`, and the `print` of all of them.

## How it works

1. **Reference semantics, like the prototype.** `q = p` gives two names for one struct; `ys = xs` for one
   list. In C a struct or list is a pointer into the **arena**, a bump allocator that is never freed
   (it is released when the program exits; Phase 3 replaces it with Atom Economy).
2. **Enums are values.** An enum is `{tag, union of payloads}`, copied like an int. `Some(3)` allocates
   nothing. `match` is a `switch` on the tag; binding a payload variable reads from the union.
3. **Recursive enums are boxed.** `enum Expr: Add(Expr, Expr)` would be infinitely big as a value. The
   type layer finds payloads that contain their own enum and stores those through a pointer.
4. **Monomorphization of the built-in generics.** `list[i64]`, `list[Point]` and `Option[str]` are
   different C types, each with its own functions. The code generator collects every type that occurs,
   puts them in dependency order, and defines each once.
5. **Printing is generated per type.** For every list, struct or enum that `print` or `str` can reach,
   there is a small formatter function (`sct_fmt_s_Point`). Strings are quoted inside values, raw at
   the top. The prototype prints an `f32` with 32-bit digits only when it knows the static type; the
   formatters carry a `known` flag to reproduce that.
6. **A `for` over a list copies the list first**, as the prototype does, so appending inside the loop
   does not change what it walks over.
7. **Strings** are immutable. `+` allocates a new string. Comparison is `memcmp`, which orders UTF-8
   the same way as comparing code points.

## Key ideas

- **Choose the representation by how the value is used.** Mutable shared things are pointers; small
  immutable things are copied.
- **Lay out types before using them.** C needs a type's definition before anything that holds it by value.
- **Generate small, boring functions.** The formatters are simple, repetitive and correct by construction.

## Three things to try changing

1. Make `Option[i64]` a pointer (allocate on `Some`). What gets slower in a loop calling `find`?
2. Print a list of 1,000,000 numbers and time it. Where would a buffer help?
3. Add a `list.pop()`: which three places change (checker, lowering, runtime)?
