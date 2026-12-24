# Scepter progress

Phase 5 is running. Phase 4.5 is finished (released as v0.4.0), Phase 4 as v0.3.0; Phase 0 leftovers are
carried forward (below).

# Phase 5 progress: run real language models (v0.5.0)

Started 2026-12-24. Rules: CLAUDE.md "Working mode: autonomous (Phase 5)".

## Resume point of Phase 5

**Now:** M3 (first chat) is committed and pushed (2026-12-24, up to a6081ea). CI: 6 of 8 jobs green. A second fix is ready: gcc 15 warns
about code that cannot be reached, and `exp` of what is not a number was undefined in C.
**Next:** Aaron's okay for the fix, CI green, then M4 (fast quantized kernels; the 1B Q4_K_M model already runs, at 3 tokens per second
with the plain code). A prototype of the Q8_0 kernel reads 14 GB/s with 4 threads and 17 to 18 with 6.
**For M4, from Aaron (2026-12-24):** quantize the matrix of the output (the LM head) too, and fuse the final norm into it; fuse every RMSNorm into
the product that follows it; compute the gate and up projections in one pass. Report writing as GB/s and part of the measured memory bandwidth,
reading as GFLOP/s and part of the peak, and race llama.cpp on the same file with the same threads (`tools/llm_speed.py`).
**Targets for M4, from Aaron:** writing with Q8_0 and Q4 at 80% or more of the measured 22.4 GB/s; reading faster than llama.cpp, with an int8
product (VNNI, packed weights, quantized activations), at 45 to 55% of the 455 GFLOP/s; SmolLM2 and Qwen2.5-0.5B, with Q8_0 and
Q4_K_M, in every table; the same method of racing, and every result in docs/llm/speed.md.
**Snapshot:** `D:\Aaron\T3 Code\Scepter-snapshots\P5-M4-20261224-1449` (before M4).
**Not committed:** that fix.
**Models:** `D:\Aaron\T3 Code\scepter-models` (docs/llm/models.md), 2.9 GB.

- [x] M0: gate and audit (done), `.scep` (done), decisions DQ-67 to DQ-73 (done), logo and file icon (done)
- [x] M1: model files (GGUF, safetensors)
- [x] M2: tokenizer
- [x] M3: first chat
- [ ] M4: quantized kernels
- [ ] M5: speed per CPU
- [ ] M6: speculative decoding, early exit
- [ ] M7: sparsity, mixture of experts
- [ ] M8: profiles and an auto-tuner in Vizier
- [ ] M9: benchmarks
- [ ] M10: release v0.5.0

# Phase 4.5 progress: speed, Vulkan GPU and the VS Code extension (v0.4.0)

Plan: .private/prompts/PHASE4_5_PROMPT.md. Started 2026-12-22. Rules: CLAUDE.md "Working mode: autonomous
(Phase 4.5)".

## Resume point of Phase 4.5

**Now:** Phase 4.5 is finished and released as **v0.4.0** (2026-12-24), with CI green on Linux and Windows.
All work is on `main`; the branch `phase-4.5` is deleted. The extension is called `scepter-lang`, because the name `scepter` is
taken on the Marketplace. Aaron published 0.4.0 there on 2026-12-23, for Windows x64.
**Extension 0.4.1 (2026-12-24, on `main`, not on the Marketplace yet):** packages for five systems: `.github/workflows/extension.yml`,
`editors/vscode/server.mjs` (`npm run server`), musl's license. Tested here for win32-x64; the other four are built
and tested by the workflow only. Next: all five jobs green, then Aaron uploads the five packages together.
**Open:** KNOWN_ISSUES.md; "Not done" in docs/phase4_5-report.md.
**M9 in detail:** bench/compare.py (`bench-compare`), bench/history.md, docs/demos.md, docs/study/phase4_5-M9.md. Before
it, for Aaron: `grad` of `grad` through `LayerNorm` is back; `matmul2d` measured again (laptop 1.41, Linux CI 0.47).
**Extension for the Marketplace (2026-12-23):** new icon, the server for win32-x64 is in the package
(`npx vsce package --target win32-x64`, or `python tasks.py vsix`), licenses by cargo-about (`npm run licenses`), tests for
a package with and without a server. Open: a workflow for the other systems. Aaron uploads by hand, after the push.
**Before the commit of v0.4.0:** an editor test failed once in `check` ("fixes a misspelled name", cancelled by VS Code), and
with gcc two LayerNorm comparisons with rows of one number are 1.7 times over the tolerance (clang: none).
**M10 in detail:** docs/phase4_5-report.md, CHANGELOG 0.4.0, devlog 006 (draft), README, version 0.4.0.
**M2 in detail:** GPT training 0.70 and inference 0.72 of PyTorch's time (was 1.22 and 1.13). `sct_t_linear`,
`sct_t_layer_norm`, `sct_t_attention` and their gradients at the end of `runtime/tensor/sct_kernels.c`; `gelu` and
`gelu_slope` as elementwise operations; `orb._linear` and so on in shapes.rs; `reshape` as a view; the attention cache
(`nn.attention_cache`, `extend`) in orb.nn and tiny_gpt. `-DSCT_GUARD` (buffers that end at a forbidden page) runs in
`check`. A crash of v0.3.0 is fixed: `orb.arange(n) + at`. docs/perf/gpt-profile-after.md, bench/RESULTS-phase4_5.md,
docs/study/phase4_5-M2.md. Not done: GELU and bias inside the product before them, `vec` in the kernels (they are C),
threads pinned to the fast cores (measured before: nothing to gain), fused versions for the GPU.
**M4 in detail:** `compiler/scepter-vizier/src/gpu/programs.rs` (place, gather, scatter, argmax, product),
`runtime/gpu/sct_gpu.c`, tests/gpu/05 to 07, `tools/gpu_report.py`, the setting `scepter.device`. A GPT training step
leaves nothing to the CPU. Two bugs of M3 are fixed: `orb.set_parameters` moved models back to the CPU (so M3's "GPT on
the GPU" ran on the CPU), and a barrier was missing between batches (found by reading; no test can show it).
docs/gpu.md, docs/study/phase4_5-M4.md. Not done: fused attention and normalisation (M2), subgroup reductions
(cut order), staging for discrete GPUs. Not checked: the validation layer's synchronisation checks (silent even without
any barrier, so worth nothing); its core checks find nothing.
**WSL is broken (2026-12-23):** C: was full (9 MB), and Ubuntu's disk went read-only with I/O errors. Do not use it before
Aaron has made room on C: and restarted it (`wsl --shutdown`). Afterwards: tests/gpu/05 and 06 with ASan and UBSan.
**Benchmarks rerun after M3 (2026-12-23, nothing recorded in bench/history.md yet, that is M9):** no slowdown
against v0.3.0. The first run looked up to 15% worse on single rows (mandelbrot, GPT inference), so v0.3.0 was built
again and raced against the working tree, with the old binary entered twice as a control: GPT training 1.00 and
inference 1.01 at 6 threads; at 8 threads 1.02 and 1.09, where the old build differs from itself by 0.97 and 1.09.
**For M9:** `bench-compare` must build the last release and race it, with such a control. Numbers from another day
differ by more than the 5% limit without any change in the code. (GPT was slower than PyTorch then; M2 changed that.)
**M3 in detail:** `compiler/scepter-vizier/src/gpu.rs` + `gpu/` (kernels to SPIR-V, own math functions),
`runtime/gpu/sct_gpu.c` (shared memory, batches, hazard tracking, pipeline cache, fallback), `--gpu-report`,
`SCEPTER_GPU`, `python tasks.py gpu-test`, tests/gpu/. Tried on the Intel iGPU and on lavapipe in WSL (gcc, ASan and
UBSan). `spirv-val` and lavapipe are unpacked in WSL in ~/vk/root (no admin). CI job `gpu` has not run yet. Not done:
staging for discrete GPUs (none to try it on). docs/gpu.md, docs/study/phase4_5-M3.md.
**M8 in detail:** `editors/vscode` (package 0.4.0, needs VS Code 1.105): grammar, snippets, language client,
commands, tasks, status bar, walkthrough. `python tasks.py ext-test` (8 unit tests, the grammar test, 16 tests
in a real VS Code) and `vsix [--test]`. CI job `extension` (not run yet: nothing is pushed). docs/editors.md:
Neovim tried, Helix only `--health`, Zed not supported. Not done: `scepter.device` (waits for M3/M4), a debug
configuration (cut order), publishing (needs Aaron's accounts). docs/study/phase4_5-M8.md.
**M7 in detail:** completion, signature help, rename, quick fixes, inlay hints, semantic tokens, folding.
`Workspace::trial` (a copy with other texts) is what completion on broken lines and rename are built on.
`tests/properties.rs`: completion offers all 9,769 used names, 1,788 renames there and back.
docs/study/phase4_5-M7.md.
**M6 in detail:** `compiler/scepter-lsp` (binary `scepter-lsp`, also `scepter lsp`): diagnostics, hover with
shapes and `##` docs, definition, type definition, references, highlights, outline, workspace symbols,
formatting. Tolerant front end: `lex_tolerant`, `parse_tolerant`, `load_tolerant`, `check_tolerant`.
`python tasks.py lsp-test` (`--long`: 20,000 fuzz cases and the latency). 18 ms for 1,000 lines (goal 300).
docs/lsp.md, docs/study/phase4_5-M6.md.
**M5 in detail:** `compiler/scepter-syntax/src/fmt.rs` (`format(&Source)`, also for the language server),
`scepter fmt <paths> [--check]` and `scepter fmt -`; 20 tests in `tests/fmt.rs`, among them every program in
the repository with scrambled white space; every `.scep` file outside tests/corpus is formatted, and
`tasks.py fmt` / `fmt-check` (part of `check` and CI) cover them. Study note: docs/study/phase4_5-M5.md.
**Done:** M0 (gate: docs/audit-phase4.md, bench/history.md, DQ-61 to DQ-66, CLAUDE.md rules, spec v0.4
outline) and M1 (SIMD `vec` extended, the aliasing proof documented and given a negative test).
**M1 in detail:** whole-number lanes (`vec[i32, 8]`, `vec[i64, 4]`), `fma`, comparisons giving a mask
(DQ-66), `select`, `& | ^`, `.max()`, `.min()`; `tests/native/09_vec_extended.scep` and the rewritten
`02_vec_errors.scep`; `tests/memory/27_aliased_lists.scep` (a function given the same list twice);
docs/simd.md and docs/study/phase4_5-M1.md. The proof itself is from v0.3.0, not new here.
**Checked after M1:** 173 programs on both back ends, release and LLVM; the whole workspace's unit tests;
436 Orb comparisons and 61 GPT tensors; rc_fuzz 60; loop_fuzz 40; alias_test (9 vector additions with the
proof, 0 without).
**Released on the way:** v0.3.0, tagged at a3be232 with CI green on Linux and Windows.
**Uncommitted:** the gate documents, M1, M3, M6, M7, M8, M5 (with about 200 reformatted `.scep` files), and from M2: `bench/phase4/ab.py` (one measurement at a
time, with a control), the pool's `-DSCT_PROFILE` timers, the compiler reading `runtime/` from the repository.
**Snapshot:** D:/Aaron/T3 Code/Scepter-snapshots/P45-M10-20261223-1915 (M10 done, full `check` green).
**Next task:** M4: `sct_gpu_matmul` (returns NULL now), then gather, take, scatter_add, put_add and argmax, whole-number
reductions, `--device` for the demos, measuring when the GPU is worth it. After it: the setting `scepter.device`.
**Open from M2:** the speed work itself. The diagnosis is done (docs/perf/gpt-profile-before.md, third
round). The threads are about 90% busy, waking them is cheap, and waiting on the slow cores costs at most
9%. Equal splits, smaller pieces, a higher one-thread limit, longer waiting and 4, 5 or 8 threads were all
measured: none beats what the pool does now. (Two claims from 2026-12-22 were wrong and are corrected
there: the benchmarks behind them had overlapped.)
**So M2 continues with** less work and fewer passes over memory: fused softmax, LayerNorm and RMSNorm,
GELU, each with its gradient, then the small products in the heads. **Not written yet.** A safety filter
stopped the reply that was about to write it (2026-12-23), so Aaron decides how that part gets done.
**Measuring:** `python bench/phase4/ab.py gpt "now|6|" "other|6|-DFLAG"`. Never two at a time (it refuses).
Under 5% is noise. A debug compiler now reads `runtime/` from the repository, so no rebuild is needed.
**Open speed work (M2):** the GPT training step is 228 ms with 6 threads (target 200, PyTorch 216); with 8
threads it is 274 ms and unsteady (PyTorch 211), cause unknown. Profile: bench/RESULTS-phase4.md.
**Design notes:** docs/phase4-design.md (Phase 4).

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
- [x] Step 1: scaffolding (prototype/, tools/scep_test.py, tasks, CI, docs stubs)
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
