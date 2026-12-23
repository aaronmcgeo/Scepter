# Phase 2, M4: the C backend and the runtime

Code: [compiler/scepter-codegen-c](../../compiler/scepter-codegen-c/src) (`emit.rs`: SIR to C, `ctypes.rs`:
types and literals), [runtime/](../../runtime) (`scepter_rt.h`, `scepter_rt.c`) and the driver
(`compiler/scepter-driver/src/{main,build,cc}.rs`).
Tests: `compiler/scepter-codegen-c/tests/` (17 insta snapshots of the generated C),
`compiler/scepter-driver/tests/native.rs` (compile and run every program), and the Python tools.

## What it does

`scepter run "x.scep"` lexes, parses, checks and lowers the program, writes it out as one C file,
calls a C compiler (clang, gcc or `zig cc`) and runs the result. `scepter emit-c "x.scep"` shows the C.
`--release` compiles with `-O3`.

## How it works

1. **One SIR block = one C label.** The generated function declares all its locals, then lists the
   blocks. A jump is a `goto`. That looks odd, but `-O3` rebuilds loops from the jumps, so the speed is
   the same as hand-written loops. (The `.c` file is for the compiler; read the SIR dump instead.)
2. **Types.** Integers, floats and bool are C scalars. `str` is `{pointer, length}`. A list is a pointer
   to `{data, len, cap}` (one C type per element type, made by the macro `SCT_DEFINE_LIST`). A struct is
   a pointer into the arena. Enums, `Option` and `Result` are small tagged unions passed by value.
3. **The runtime** has a hot half in the header (`static inline`: checked arithmetic, list access, the
   allocator) and a cold half in a `.c` file (error messages, number formatting). It is embedded in the
   compiler with `include_str!` and written next to the generated C.
4. **Checked arithmetic.** `a + b` on an `i64` becomes `SCT_ADD(i64, int64_t, a, b, &L7, "i64")`. In a
   debug build the macro calls `__builtin_add_overflow` and stops with E0503; in a release build it
   is a plain addition (`-fwrapv` makes wrap-around defined). Division by zero, shifts, bounds and
   conversions are checked in both.
5. **Run-time errors look like compile errors.** Every instruction that can fail points at a `sct_loc`
   (file, line, column, underline width, the source line). `sct_panic` prints the same text the compiler
   prints, flushes stdout, and exits with 70.
6. **Python's float printing in C.** `print(0.1 + 0.2)` must say `0.30000000000000004`. The runtime
   tries `%.1e`, `%.2e`, ... until reading the text back gives the same double, then lays the digits
   out the way Python does (`1e-05`, `1e+16`).
7. **Why evaluation order matters.** `xs[f()] = g()` runs `g` first in the prototype, so the lowering
   copies that and the C is written in that order; C itself leaves argument order unspecified.

## How it is tested

- `python tools/scep_test.py --backend both` runs a program on the interpreter and on the compiler and
  requires the same stdout, stderr and exit code. 95 programs (the 20 examples and 75 focused ones in
  `tests/conformance/`), with clang and with gcc, on Windows and under Linux.
- `tools/run_diff.py` does the same for every runnable program of the prototype's own tests, and for
  mutated variants of them.
- The runtime was compiled with `-Wall -Wextra -Werror` by both compilers, in both modes.

## Key ideas

- **Policy lives in one place.** Debug versus release is a compile-time flag in one header, so there is
  one generated C file and one set of tests.
- **Make errors part of the product.** A run-time failure prints the same excerpt and underline as a
  compile error.
- **The reference implementation is the specification.** Whenever the C and the interpreter differed
  (the order of evaluation, `pow`, `len` of a string) the interpreter was right, because tests compare.

## Three things to try changing

1. Run `scepter emit-c` on example 07 and find `SCT_ADD`. Compile with `--release` and look at what
   `fib` becomes in the C compiler's assembly (`cc -S -O3`); is the call counter gone?
2. Change `SCT_MAX_DEPTH` in `scepter_rt.h` to 100 and run `tests/conformance/27_recursion_ok.scep`.
3. Make `print` flush after every line (add `fflush(stdout)` to `sct_print_end`). How much slower is a
   program that prints 100,000 lines?
