---
title: "Scepter compiles to native code"
date: 2026-12-21
phase: 2
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below is from bench/RESULTS.md, measured
on 2026-12-21. Edit it in your own voice before publishing; nothing here is published. -->

## What I did

Phase 2 built `scepter`, the first real compiler for Scepter. It is written in Rust, about 11,000
lines in five crates (plus 2,200 lines of tests and an 850-line C runtime), and it turns a `.scep` file into C, which clang or gcc turns into a native
program. `scepter run examples/19_particles.scep` now runs as a native program instead of going through the
Python interpreter.

Like Phase 1, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote
the code and logged every decision in `docs/decisions.md`.

## The trick that made it trustworthy

The Python prototype from Phase 1 became the referee. For every program, the compiled version must
print exactly the same bytes and exit with the same code as the interpreter: output, error messages,
the `^^^` under the mistake, everything. 95 hand-written test programs, 348 programs collected from the
prototype's own tests, and thousands of randomly mutated programs are compared on every change.

The comparison found real bugs, in both directions: in the prototype, a constant could be called like a
function and `~5u8` came out as -6. In the compiler, a `range` loop changed its step when the variable
did, and on Windows `10.0 ** 300.0` printed one digit wrong because MinGW's `pow` is not the one
Python uses.

## Numbers

| | Laptop (i3, Windows) | Linux CI machine |
| --- | ---: | ---: |
| `fib(35)` vs hand-written C | +5% | -16% |
| 256x256 matrix multiply vs C | +21% | -10% |

The goal was "within 10% of C". The Linux machine is quiet and gives precise numbers; my laptop varies
by 10 to 25% between runs. The matrix gap on the laptop is the bounds checks that release builds keep:
without them (`--unchecked`) it is +3%.

One lesson: the first matrix number was 2.6 times slower than C, with the same machine instructions in
the inner loop. The cause was memory, not code: growing lists left their old buffers behind, so the
matrix rows were spread out and fell out of the cache. Growing in place fixed it.

## What is still missing

Memory is never freed until the program ends (an "arena"). That is fine for now and wrong for real
programs, and it is exactly what Phase 3 is about: Atom Economy.

## Next

Phase 3: the Atom Economy memory model, and an LLVM backend next to the C one.
