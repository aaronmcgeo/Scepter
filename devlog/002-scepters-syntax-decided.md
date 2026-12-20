---
title: "Scepter's syntax, decided"
date: 2026-12-21
phase: 1
draft: true
---

<!-- DRAFT written by Claude in autonomous mode, from the repo (git log, PROGRESS.md,
docs/decisions.md). Every fact below was checked against the repo on 2026-12-21. Edit it in your
own voice before publishing; nothing here is published. -->

## What I did

Phase 1 was a question: what should Scepter actually look like? I answered it by building a
throwaway prototype in Python: a lexer, a parser, a type checker and a tree-walking interpreter,
about 4,200 lines in `prototype/`. The prototype will be thrown away. What stays is the spec
(`docs/syntax-spec-v0.md`), 30 recorded design decisions, and 20 example programs.

I worked on this with Claude Code in an autonomous mode: I set the rules and the goal, and Claude
wrote the code and proposed each design choice with its trade-offs. Every choice is logged in
`docs/decisions.md` with the reason "autonomous default", so I can read them later and overrule any
of them.

The language is Python's syntax with static types: `def`, indentation, `struct`, `enum`, `match`,
lists, `Option` and `Result`, explicit number types (`i8` to `u64`, `f32`, `f64`) and a pipe
operator `|>`. No implicit conversions: `1 + 2.0` is an error, and the message tells you to convert.

## What surprised me

How much a type checker is about *literals*. The number `1` has to be an `i64` here, an `f64`
there, and a `u8` somewhere else. Passing an "expected type" down into every expression solved it.
The same trick types `[]`, `Nothing` and `Ok(...)`.

## What was hard

Deciding what is a *reference* and what is a *value*. In the prototype a struct or list behaves like
a Python object: two names can point at the same one. That is fine for a prototype, but it is
exactly the question Atom Economy has to answer for real memory, so it is the first thing on the
Phase 2 list (`docs/phase2-handoff.md`).

## Numbers

- 20 example programs, all passing; 3 of them are deliberate errors with exact error codes.
- 270 prototype tests, plus the 63 exercise tests from Phase 0; CI is green on Linux and Windows.
- 42 error codes, each with the exact characters underlined and, where possible, a one-line fix.
- `fib(25)` takes about 2 seconds in the tree-walking interpreter. Speed is not a goal in this phase.

## Next

Phase 2: the real compiler, in Rust, producing C. First decision: the memory model. Then the lexer,
parser and checker ported test by test from the prototype, then a C backend that runs the same 20
examples.
