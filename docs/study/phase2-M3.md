# Phase 2, M3: SIR and lowering

Code: [compiler/scepter-ir](../../compiler/scepter-ir/src): `sir.rs` (the data types and the text
form), `lower.rs` (AST to SIR), `validate.rs`, `passes.rs`.
Tests: `compiler/scepter-ir/tests/` (`snapshots.rs` with 17 insta snapshots, `passes.rs`).
`scepter check "<file>" --dump-sir` prints the SIR of any program.

## What it does

The AST is a tree of nested expressions. A computer works in flat steps, so the lowering turns the
tree into a **list of basic blocks**: each block is a straight run of instructions ending in a jump.
Everything that was structured (`if`, `while`, `for`, `match`, `and`, `or`, `?:`) becomes blocks.
`print(f(x) + 1)` becomes `t1 = call f(x)`, `t2 = const 1`, `t3 = t1 + t2`, `print(t3)`.

## How it works

1. **Locals.** Every value lives in a numbered local with a type: a *variable* (a source name) or a
   *temporary* (made by the lowering). An instruction names its inputs and its output.
2. **The checker did the thinking.** The lowering never looks a name up or guesses a type. It reads
   the checker's tables: this call is a built-in, that one a method; this attribute is a field; `1`
   here is an `f64`.
3. **Blocks.** `new_block`, `emit`, `terminate`. After a `return` or `break` the lowering starts a fresh
   block, so code that follows (dead code) can still be lowered. The dead-block pass removes it.
4. **`match`** on an enum, `Option` or `Result` reads the tag once and ends in a `switch`; every case
   body is its own block that first pulls the payload values out of the enum. Matching numbers or
   strings is a chain of equality tests. The "no case matched" block is only reachable if the checker
   was bypassed.
5. **`for`.** `range` loops use two small instructions (`range_continues`, `range_advance`) so a
   step that would overflow the integer type ends the loop instead of wrapping. A loop over a list
   copies the list first, because the prototype does.
6. **Evaluation order is copied from the prototype**, including that `xs[i] = f()` runs `f` first.
7. **The validator** checks ids, types of every instruction, jump targets, and runs a data-flow
   analysis ("is this local assigned on every path to this read?"). It runs after the lowering and
   after every pass, so a bug in either is caught right where it happens.
8. **Passes** are tiny and exact: fold constants (never an overflow or a division, those must fail at
   run time), thread jumps and merge blocks, remove unreachable blocks, drop unused results.

## Key ideas

- **Lower early, decide late.** Control flow as blocks and jumps is the shape both C and LLVM want.
- **Make the intermediate form checkable.** A validator is cheaper than debugging bad C output.
- **Never fold what can fail.** `1 // 0` must still stop the program, so it stays an instruction.

## Three things to try changing

1. Print the SIR of example 05 and find the loop: which block is the header, which the latch? Add a
   `continue` to the source and see which jump changes.
2. Make the folding pass fold `x * 1` and `x + 0`. Is it correct for floats (`-0.0 + 0.0`)?
3. Make `match` on a `bool` use a `branch` instead of a chain of equality tests. Which test breaks?
