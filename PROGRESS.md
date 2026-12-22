# Scepter progress

Phase 4 is current (release v0.3.0). Phases 1 to 3 are finished; Phase 0 leftovers are carried forward (below).

# Phase 3 progress: Atom Economy, standard library, LLVM (v0.2)

Plan: PHASE3_PROMPT.md. Started 2026-12-22. Rules: CLAUDE.md "Working mode: autonomous (Phase 3)".

## Resume point

**Now:** Phase 4 is finished as v0.3.0. Aaron agreed to the commit on 2026-12-22 ("ok we shall commit phase 4 we can improve it in the next phase").
**Next phase:** 4.5 (v0.4.0): the Vulkan back end, and the open speed work.
**Open speed work:** the GPT training step takes 228 ms with 6 threads (target 200, PyTorch 216). With 8 threads it is slower and unsteady (274 ms, 233 to 334; PyTorch 211); the cause is not known. Profile: bench/RESULTS-phase4.md.
**Design notes for the whole phase:** docs/phase4-design.md.

## Milestones

- [x] P3-M0 Gate and decisions
- [x] P3-M1 Modules: import / from-import, qualified names, E0306 to E0308, 6 multi-file programs identical on both backends
- [x] P3-M2 Memory foundation (RC, allocator, leak tracker; arena removed): all programs leak-free, rc_fuzz 300/300, ASan/LSan/UBSan 107/107 + 100 fuzz
- [x] P3-M3 Atom Economy optimizations: matmul2d 672M -> 771 count changes; all tests, rc_fuzz 300 and ASan 260 green
- [x] P3-M4 Cycles: 9 cycle programs leak-free on both backends; rc_fuzz 900 with random cycles; acyclic C unchanged
- [x] P3-M5 Standard library: std.math/string/fmt/io/fs/time/random/env, list methods, dict/set; tests/stdlib 22 on both backends; map/filter/reduce and f-strings deferred
- [x] P3-M6 LLVM backend: textual IR + generated C helpers, LTO in release, --backend/emit-llvm; C vs LLVM byte-identical on 290 runs; default with clang
- [x] P3-M7 par for: thread pool, race checker (E0415, E0416), atomic RC during loops; tests/par/ (12 programs); speedup recorded. SIMD `vec` cut to Phase 4 (prompt's cut order)
- [x] P3-M8 Performance: 6 new benchmarks + C references, both back ends, bench/RESULTS.md (geomean 1.41x C, target missed, analysed); LTO + inlining fixes
- [x] P3-M9 Release v0.2.0: docs, report, CHANGELOG, devlog 004 draft (not published), tag v0.2.0, GitHub release

### Phase 4 (tensors, grad, Orb on the CPU; release v0.3.0)

- [x] P4-M0 Step 0: audit, repo moved to D:\\Aaron\\T3 Code\\Scepter, prompts private, scepter-vizier crate + --vizier-report, DQ-51 to DQ-60, spec v0.3
- [x] P4-M1 Branding: tools/brand.py, assets/brand/, README header, docs/brand.md
- [x] P4-M2 Shape types
- [x] P4-M3 Tensor runtime and reference primitives
- [x] P4-M4 Vizier tensor passes and CPU kernels
- [x] P4-M5 `grad`
- [x] P4-M6 Orb v0.1
- [ ] P4-M7 Vulkan back end: **moved to Phase 4.5 (v0.4.0)**
- [x] P4-M8 Demos (CPU)
- [x] P4-M9 Benchmarks (published; the 200 ms target is missed)
- [x] P4-M10 Docs, report, final checks, the commit question

# Phase 2 progress: Stage 0 compiler (Rust, emits C)

Plan: PHASE2_PROMPT.md. Started 2026-12-21. Rules: CLAUDE.md "Working mode: autonomous (Phase 2)".

## Resume point

**Now:** PHASE 2 IS FINISHED (v0.1.0, 2026-12-21). Open: publish devlog 003 (Aaron's go-ahead).
**Last completed task:** P2-M8: docs, report, CHANGELOG, tag v0.1.0, GitHub release.
**Next task:** Phase 3 (Atom Economy, LLVM backend): see docs/phase2-report.md, Recommendations.

## Milestones

- [x] P2-M0 Gate and setup (workspace, driver, cc detection, tasks; CI smoke test)
- [x] P2-M1 Syntax (lexer, Pratt parser, AST, diagnostics): 80 tests + 40 insta snapshots, byte-identical to the
      prototype on all examples and 1,000+ mutated programs; E0210 and the 20-error cap added to both
- [x] P2-M2 Sema (resolver, types, inference, match exhaustiveness, E03xx/E04xx): `scepter check` is identical to the
      prototype on 368 programs and 2,300+ fuzzed mutants; 37 focused tests; one prototype bug fixed (calling a constant)
- [x] P2-M3 SIR and lowering (17 insta snapshots, validator after every pass, 14 pass/validator tests)
- [x] P2-M4 C backend, core: runtime (checked arithmetic, errors, float printing), codegen, driver; examples 01 to 10
      identical to the prototype
- [x] P2-M5 C backend, data: structs, enums, lists, strings, Option/Result, recursive enums, arena; examples 11 to 20 and
      75 conformance programs identical to the prototype; generated C warning-free on clang and gcc
- [x] P2-M6 Driver polish: build cache, --release/--unchecked/--cc/--keep-c/--debug-lines, tensor policy, WSL Linux check
      (Linux CI result: see the release notes)
- [x] P2-M7 Performance: bench/ (fib, flat matmul, list-of-lists matmul, C references), hyperfine, RESULTS.md;
      fib +5% (met), matmul +21% (+3% unchecked; gap explained); lists now grow in place
- [x] P2-M8 Release v0.1.0: README, compiler-architecture.md, phase2-report.md, CHANGELOG, devlog 003 DRAFT, tag

## Exit criteria (PHASE2_PROMPT.md section 2)

- [x] `scepter run` gives the expected output for all 20 examples
- [x] Compile errors match the spec registry (code, file:line:col, style)
- [x] Differential test: compiled output identical to the prototype's
- [x] Unit, snapshot and conformance tests green on Linux and Windows CI
- [x] Benchmarks: fib(35) and 256x256 f64 matmul vs hand-written C (bench/RESULTS.md)
- [x] Debug builds catch overflow, bounds and division by zero (E05xx); release policy decided
- [x] Docs: README quick start, docs/compiler-architecture.md, docs/phase2-report.md, CHANGELOG.md
- [x] Tag v0.1.0 and GitHub release

# Phase 1 progress: Python prototype (finished)


Started early on 2026-12-20 (see docs/decisions.md). Target: about 8 weeks, with light weeks for
exams (dates not given yet). Dates shift with the real start of M1. Plan: Appendix 2 of
PHASE1_PROMPT.md.

## Resume point (autonomous mode)

**Now:** PHASE 1 IS FINISHED (M0 to M7, 2026-12-21). Only open item: publishing devlog 002 (Aaron's go-ahead).
Next phase: Phase 2 (Rust compiler). Start with the memory-model decision in docs/phase2-handoff.md, section 4.
Still open from Phase 0 (carried forward, below): pylox, MSVC toolchain, devlog 001.

## Setup steps (Part B)

- [x] Step 0: Phase 0 gate (passed with `start Phase 1 anyway`)
- [x] Step 1: scaffolding (prototype/, tools/sct_test.py, tasks, CI, docs stubs)
- [x] Step 2: skills (`design`, `spec`, `example`), CLAUDE.md, progress skill, this section
- [x] Step 3: design-question queue in docs/design-questions.md, Batch A decided

## Milestones

- [x] M0 · Setup (week 1): Batch A decided (DQ-01 to DQ-06); scaffolding green in CI
- [x] M1 · Lexer (weeks 1 to 2), needs Batch A: `test_lexer.py` passes (61 tests); `tokens` works.
      Written from the Phase 0 indent lexer; study note: docs/study/M1.md
- [x] M2 · Parser (weeks 2 to 3), needs Batch B: `test_parser.py` passes (66 tests); `ast` dumps all 20 examples.
      All 30 design questions decided here (DQ-21 and DQ-29 deferred); full spec; examples 01 to 20 drafted; docs/study/M2.md
- [x] M3 · Interpreter core (week 4), needs Batch B: examples 01 to 10 pass (also 11 to 15, 19, 20 run).
      `python tasks.py examples` is not in `check` yet: 16 to 18 need the M5 checker. docs/study/M3.md
- [x] M4 · Data (week 5), needs Batch C: examples 11 to 15 pass (17 tests added; docs/study/M4.md)
- [x] M5 · Type checker (week 6), needs Batch D: `test_checker.py` passes (80+ tests); examples 16 to 18
      give their exact codes; `examples` is now part of `check`; docs/study/M5.md
- [x] M6 · Diagnostics and AI syntax (week 7), needs Batch E: all 20 examples pass; `examples` is required
      in CI (continue-on-error removed); error showcase written; docs/study/M6.md
- [x] M7 · Wrap-up (week 8): spec frozen (v0), docs/phase2-handoff.md written, devlog 002 DRAFTED (not published),
      exit check run: every criterion met except "devlog 002 published" (needs Aaron's go-ahead)

If time runs short: cut M6's AI-syntax parsing first, then "did you mean". Never cut the spec,
the decisions or the type checker.

## Exit criteria

- [x] `docs/syntax-spec-v0.md`: complete EBNF grammar, every construct with at least one example, keywords, precedence table, indentation rules
- [x] All design questions in `docs/design-questions.md` decided (in `docs/decisions.md`) or deferred with a reason and target phase
- [x] The prototype runs all 20 sample programs with the expected output (`python tasks.py examples`)
- [x] The type checker catches: undefined name, type mismatch, wrong argument count or type, wrong return type, unknown struct field, non-exhaustive `match`
- [x] Every error has a code, file:line:column, a source excerpt with `^^^`, and a one-line help when possible; three favourites in `docs/error-showcase.md`
- [x] Unit tests for every stage pass in CI on Linux and Windows
- [ ] Devlog 002 published: "Scepter's syntax, decided" (DRAFTED in devlog/002-scepters-syntax-decided.md; publishing needs Aaron's go-ahead)
- [x] `docs/phase2-handoff.md` written

# Phase 0 progress (carried forward)

21 December 2026 to 4 January 2027. Everything unticked continues alongside Phase 1.

## Carried forward into Phase 1

Phase 1 was started early on 2026-12-20 (see docs/decisions.md). Everything unticked below stays
open and continues alongside Phase 1. Most important for Phase 1: indent lexer, Python calculator,
pylox up to chapter 10.

## 15-day plan

**21 to 22 Dec: Setup (Modules 6 and 1)**
- [ ] Part 0 manual steps done
- [ ] Free up C: (1.5 GB free on 20 Dec), then install the MSVC C++ workload (laptop, admin) and
      switch back with `rustup default stable-x86_64-pc-windows-msvc`. Until then: GNU toolchain.
- [x] Repo scaffolded, CI green, repo public
- [x] Played with Compiler Explorer: `add` at -O0 vs -O2; the float loop with `-O3 -march=alderlake`
- [x] `learning/indent-lexer` all tests passing (reference solution + STUDY.md, autonomous mode)

**23 to 29 Dec: Compilers (Module 2)**
- [x] `learning/calculator/python` all tests passing (reference solution + STUDY.md)
- [ ] Crafting Interpreters chapters 4 to 7: scanner, AST, parser, evaluator (pylox REPL works)
- [ ] Chapters 8 to 10: statements, control flow, functions (`python tasks.py lox --upto 10` passes)
- [ ] Chapters 11 to 13: resolver, classes, inheritance (`python tasks.py lox --upto 13` passes)

**30 to 31 Dec: Autograd and memory (Modules 4 and 3)**
- [x] `learning/micrograd` all tests passing, including training (reference solution + STUDY.md)
- [ ] Watched Karpathy's micrograd video and compared it with my version
- [ ] Module 3 exercises: AddressSanitizer leak and overflow (in WSL), Python refcounts

**1 to 3 Jan: Rust (Module 5)**
- [ ] Rust Book chapters 1 to 10
- [ ] Rustlings for the same topics (`cargo install rustlings`)
- [x] `learning/calculator/rust` all tests passing, no `#[ignore]` left (reference solution + STUDY.md)

**4 Jan: Wrap up**
- [ ] Devlog 001 published ("Why I'm building Scepter")
- [ ] Decision log up to date; learning log reviewed
- [ ] Phase 0 exit checklist reviewed; plan the semester weeks (10 to 15 hours a week)

If the plan slips: finish the indent lexer, Python calculator and micrograd first. Those three
matter most for Phase 1. Lox chapters 11 to 13 and the Rust calculator can continue in January.

## Exit criteria

- [x] `learning/indent-lexer` passes all tests (INDENT/DEDENT lexer)
- [x] `learning/calculator/python` passes all tests, including variables, `%`, `**`
- [x] `learning/calculator/rust` passes all tests (no `#[ignore]` left)
- [ ] `learning/lox` (pylox, *Crafting Interpreters* part 2, chapters 4 to 13, in Python) passes the `.lox` test suite up to chapter 13
- [x] `learning/micrograd` passes all tests, including the numerical gradient check and training test
- [ ] Public repo with LICENSE, NOTICE, README, ROADMAP, decision log, PROGRESS and devlog post 001 published

## Exercise status

| Exercise | Tests passing | Last run |
| --- | --- | --- |
| indent-lexer | 12 / 12 | 2026-12-21 |
| calculator/python | 22 / 22 | 2026-12-21 |
| calculator/rust | 20 / 20 | 2026-12-21 |
| lox (up to ch. 13) | 0 / 63 | 2026-12-20 |
| micrograd | 29 / 29 | 2026-12-21 |
