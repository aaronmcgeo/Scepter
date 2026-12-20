# Phase 0 progress

21 December 2026 to 4 January 2027. Check real status with `/progress`.

## 15-day plan

**21 to 22 Dec: Setup (Modules 6 and 1)**
- [ ] Part 0 manual steps done
- [ ] Free up C: (1.5 GB free on 20 Dec), then install the MSVC C++ workload (laptop, admin) and
      switch back with `rustup default stable-x86_64-pc-windows-msvc`. Until then: GNU toolchain.
- [x] Repo scaffolded, CI green, repo public
- [x] Played with Compiler Explorer: `add` at -O0 vs -O2; the float loop with `-O3 -march=alderlake`
- [ ] `learning/indent-lexer` all tests passing

**23 to 29 Dec: Compilers (Module 2)**
- [ ] `learning/calculator/python` all tests passing (do this first, on 23 Dec)
- [ ] Crafting Interpreters chapters 4 to 7: scanner, AST, parser, evaluator (pylox REPL works)
- [ ] Chapters 8 to 10: statements, control flow, functions (`python tasks.py lox --upto 10` passes)
- [ ] Chapters 11 to 13: resolver, classes, inheritance (`python tasks.py lox --upto 13` passes)
- [ ] `/quiz 2` passed with 4 or more out of 5

**30 to 31 Dec: Autograd and memory (Modules 4 and 3)**
- [ ] `learning/micrograd` all tests passing, including training
- [ ] Watched Karpathy's micrograd video and compared it with my version
- [ ] Module 3 exercises: AddressSanitizer leak and overflow (in WSL), Python refcounts
- [ ] `/quiz 3` passed with 4 or more out of 5 (GC and Atom Economy)

**1 to 3 Jan: Rust (Module 5)**
- [ ] Rust Book chapters 1 to 10
- [ ] Rustlings for the same topics (`cargo install rustlings`)
- [ ] `learning/calculator/rust` all tests passing, no `#[ignore]` left

**4 Jan: Wrap up**
- [ ] Devlog 001 published ("Why I'm building Scepter")
- [ ] Decision log up to date; learning log reviewed
- [ ] Phase 0 exit checklist reviewed; plan the semester weeks (10 to 15 hours a week)

If the plan slips: finish the indent lexer, Python calculator and micrograd first. Those three
matter most for Phase 1. Lox chapters 11 to 13 and the Rust calculator can continue in January.

## Exit criteria

- [ ] Can explain the compiler pipeline from source to machine code without notes (checked by `/quiz`)
- [ ] `learning/indent-lexer` passes all tests (INDENT/DEDENT lexer)
- [ ] `learning/calculator/python` passes all tests, including variables, `%`, `**`
- [ ] `learning/calculator/rust` passes all tests (no `#[ignore]` left)
- [ ] `learning/lox` (pylox, *Crafting Interpreters* part 2, chapters 4 to 13, in Python) passes the `.lox` test suite up to chapter 13
- [ ] `learning/micrograd` passes all tests, including the numerical gradient check and training test
- [ ] Can explain tracing GC, reference counting and ownership, and how Atom Economy combines them (checked by `/quiz`)
- [ ] Comfortable with PowerShell, Git, Cargo, Compiler Explorer, and WSL for Linux-only tasks
- [ ] Public repo with LICENSE, NOTICE, README, ROADMAP, decision log, PROGRESS and devlog post 001 published

## Exercise status

| Exercise | Tests passing | Last run |
| --- | --- | --- |
| indent-lexer | 0 / 12 | 2026-12-20 |
| calculator/python | 0 / 22 | 2026-12-20 |
| calculator/rust | 0 / 20 | 2026-12-20 |
| lox (up to ch. 13) | 0 / 63 | 2026-12-20 |
| micrograd | 0 / 29 | 2026-12-20 |
