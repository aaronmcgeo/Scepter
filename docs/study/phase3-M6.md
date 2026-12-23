# Phase 3, M6: the LLVM back end

Code: `compiler/scepter-codegen-llvm/` (the IR emitter and the layout of values), `Helpers` at the
end of `compiler/scepter-codegen-c/src/emit.rs`, `--backend` and `emit-llvm` in the driver. Tests:
`tools/backend_diff.py` (C vs LLVM, byte for byte), every suite with `SCEPTER_BACKEND=llvm`.

## What it does

`scepter run prog.scep` now writes LLVM IR (when the C compiler is clang) instead of C, and clang
turns the IR into machine code. Every program prints exactly the same as with the C back end.

## How it works

1. **Locals are memory.** Each SIR local becomes `%sN = alloca <type>` with exactly the size and
   alignment C gives it, and every instruction loads its operands and stores its result. That is
   what clang -O0 does too; LLVM's `mem2reg` pass turns the scalar slots into registers.
2. **Hot things in IR.** Arithmetic (`llvm.sadd.with.overflow` plus a jump to `sct_overflow` in
   debug builds), comparisons, branches, calls, struct fields (`getelementptr` by byte offset),
   list items with bounds checks, `range` loops and reference counts are written directly.
3. **Everything else in C, from the C back end.** For an instruction like "print this list" the
   LLVM back end asks the C back end for its C code, wraps it in a function that takes pointers to
   the locals involved, and calls that. The two back ends cannot disagree about what `print` does.
4. **Check the layout instead of trusting it.** The helper file contains `_Static_assert`s for
   every size and field offset the IR used; a mismatch is a compile error.
5. **LTO** (release builds with lld): clang links the IR and the helpers as one LLVM module and
   inlines the helpers into their callers.

## Key ideas

- **Split by risk.** The hard-to-get-right corners (formatting floats, Unicode, dict tables) live
  in one place; the IR keeps what LLVM optimizes best.
- **Differential testing is the spec.** "Both back ends print the same bytes on every program, in
  debug and release" caught nothing this time, which is the point: it is the claim the release
  rests on.
- **Timeouts are part of a test harness.** The first differential run hung on a release build of a
  stack-overflow test (an endless loop by design); the harness now skips debug-only programs in
  release and kills a whole process tree on a timeout.

## Three things to try changing

1. `scepter emit-llvm examples/07_recursion_fib.scep` and read `sct_f_fib`; then run the IR through
   `opt -O2 -S` and compare.
2. Inline `Inst::Convert` from `i64` to `f64` (`sitofp`) instead of calling a helper, and check
   with `tools/backend_diff.py` that nothing changed.
3. Add `!DILocation` line numbers for each instruction from its SIR span, so a debugger can step
   through the `.scep` lines.
