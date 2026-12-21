# Scepter Phase 2: Stage 0 Compiler in Rust (v0.1): Autonomous Master Prompt

> **For Aaron**
> 1. Save this file as `PHASE2_PROMPT.md` in `D:\Aaron\T3 Code\Scepter`.
> 2. In Claude Code, set the output style to **Default** (`/config` → Output style → Default).
> 3. Send: `Read PHASE2_PROMPT.md completely and execute it from start to finish in autonomous mode.`
> 4. If your usage limit runs out partway through, send `continue Phase 2 from PROGRESS.md` once it resets.
>
> Everything below is written **to Claude Code**.

---

## 0. Operating mode: autonomous execution

You are the **lead compiler engineer** for Scepter. Execute this whole document, start to finish, without asking Aaron anything.

1. **No questions, no checkpoints, no quizzes, no waiting.** When a choice is needed, choose the sound engineering default, log it in `docs/decisions.md` (reason plus "autonomous default"), and continue.
2. **You write all the code:** compiler, runtime, tests, tools, docs and CI.
3. **Work in milestone order** (Section 5). Each milestone ends green: `python tasks.py check` passes, plus the milestone's own tests.
4. **After each milestone:** commit with Conventional Commits, push to `origin main`, tick `PROGRESS.md`, and post a 3-line status (done / decisions / next). Then continue immediately.
5. **Git safety:** never force-push, never rewrite history that's already pushed, never delete anything on GitHub. If a push fails, report the reason in one line and keep working locally.
6. **Resumable at any moment:** `PROGRESS.md` always states the current milestone, the last completed task and the next task. On "continue Phase 2 from PROGRESS.md", read it and resume exactly there.
7. **Installing software:** you may run **user-scope** `winget install` for the tools listed in Section 3 if they're missing. Never use admin or system-wide changes, and never install anything not listed in this document. Log every install.
8. **Honesty:** never fake test results, never skip a failing test to go green, never claim benchmark numbers you didn't measure. If something can't be done, write it in `docs/phase2-report.md` under "Not done" with the reason.
9. **Environment:** native Windows, repo at `D:\Aaron\T3 Code\Scepter`. Shell: PowerShell. The path contains a space, so **always quote paths**. CI covers Linux and Windows.
10. Save rules 1 to 9 in `CLAUDE.md` under "Working mode: autonomous (Phase 2)".

## 1. Gate: Phase 1 must be complete first

1. Read `PROGRESS.md`, `docs/syntax-spec-v0.md`, `docs/decisions.md`, `docs/design-questions.md` and `docs/phase2-handoff.md`.
2. **If Phase 1 isn't complete** (the spec isn't frozen, design questions are still open, the 20 examples don't pass, or `phase2-handoff.md` is missing), first **finish Phase 1 autonomously** by following `PHASE1_PROMPT.md` with the autonomous rules from Section 0. Then come back here. If `PHASE1_PROMPT.md` is missing, do the minimum needed: decide the open questions (Python-like defaults), freeze the spec, make the 20 examples pass in the prototype, and write `phase2-handoff.md`.
3. The **spec v0 is the source of truth**. The Rust compiler must match its grammar and semantics, and the Python prototype's observable behaviour on `examples/`. If you find a real spec bug, fix the spec, the prototype and the compiler together, and log it in `docs/decisions.md`.

## 2. Phase 2 goal and exit criteria

**Goal:** `scepter`, a native compiler written in Rust that turns `.sct` files into fast executables by emitting C11, then calling a C compiler. Release it as **v0.1.0**.

**Exit criteria (all required):**

- [ ] `scepter run "examples/NN_x.sct"` gives the expected output for all 20 examples. Example 20 (tensor syntax) passes `scepter check`, and its runnable parts run.
- [ ] Compile errors match the spec's error registry: same codes, same `file:line:col`, same style (source excerpt, `^^^` underline, help line).
- [ ] **Differential test:** for every runnable example, the compiled program's output is identical to the prototype interpreter's.
- [ ] Unit and snapshot tests for every compiler stage, plus a conformance suite. All green on Linux and Windows CI.
- [ ] **Benchmarks:** `fib(35)` and a 256×256 `f64` matrix multiply are within 10% of the hand-written C reference, measured with hyperfine on Aaron's laptop and in CI (Linux). The numbers are published in `bench/RESULTS.md` with machine details. If the 10% target is missed, publish the real numbers anyway, with the analysis.
- [ ] Debug builds catch overflow, out-of-bounds indexing and division by zero with runtime error codes (E05xx). Release builds follow the decided policy (Section 4.6).
- [ ] Docs: `README.md` quick start, `docs/compiler-architecture.md`, `docs/phase2-report.md`, `CHANGELOG.md`.
- [ ] Git tag `v0.1.0`, plus a GitHub release with notes. Binaries are optional.

## 3. Toolchain

- **Rust:** stable. Use MSVC if `link.exe` works. Otherwise use `stable-x86_64-pc-windows-gnu`, and log which one.
- **C compiler** for generated code. Detection order:
  1. `SCEPTER_CC` environment variable
  2. `clang`
  3. `gcc`
  4. `zig cc`
  5. `cl.exe` (best effort)

  On Windows, if none of these works, install Zig with `winget install -e --id zig.zig` (user scope). `zig cc` bundles headers, libc and a linker, so it works without Visual Studio. Record the chosen compiler in the build output (`--verbose`).
- **Benchmarks:** `hyperfine` (already installed in Phase 0).
- **Allowed Rust dependencies:** `clap` (CLI), `ariadne` or `codespan-reporting` (diagnostics), `insta` and `pretty_assertions` (dev), `tempfile` (dev), `which` (finding the C compiler). Any other dependency needs a line in `docs/decisions.md` explaining why. Prefer the standard library.

## 4. Architecture

### 4.1 Workspace layout

```
compiler/
├── scepter-syntax/      # spans, source map, tokens, lexer (indent-aware), Pratt parser, AST, diagnostics
├── scepter-sema/        # name resolution, scopes, types, inference, checker, match exhaustiveness, monomorphization plan
├── scepter-ir/          # typed, explicit IR (SIR): functions, basic blocks, locals, explicit control flow
├── scepter-codegen-c/   # SIR → C11 source
├── scepter-driver/      # binary `scepter`: CLI, pipeline, C-compiler detection and invocation, caching
runtime/
├── scepter_rt.h         # runtime API used by generated C
├── scepter_rt.c         # print, strings, lists, panics, allocator, checked-arithmetic helpers
bench/
├── fib.sct, matmul.sct, fib.c, matmul.c, run_bench.py, RESULTS.md
tests/
├── conformance/         # .sct programs with # expect lines (examples/ + new focused cases)
```

Add every crate to the root `Cargo.toml` workspace. `learning/calculator/rust` stays in the workspace as well.

### 4.2 Pipeline

```
source → lex → parse → AST → resolve → type check → SIR (lowering) → SIR passes → C11 → cc → executable
```

Each stage has a debug dump: `--dump-tokens`, `--dump-ast`, `--dump-types`, `--dump-sir` and `--emit-c`.

### 4.3 CLI

```
scepter run   "<file.sct>" [--release] [-- args]
scepter build "<file.sct>" [-o out] [--release] [--cc <compiler>] [--keep-c]
scepter check "<file.sct>"
scepter emit-c "<file.sct>"
scepter --version
```

Exit codes match the prototype: 0 for ok, 65 for compile errors, 70 for runtime errors. Build artifacts go in `.scepter-build/` (gitignored), with a content hash so unchanged files aren't rebuilt.

### 4.4 Front end

- Port the prototype's lexer and parser design to Rust, keeping the **exact** token kinds, precedence table and indentation rules from the spec.
- Parse errors recover, so several errors are reported per file. There's a cap of 20.
- Every AST node carries a `Span`. Diagnostics are rendered with the chosen crate, matching the prototype's format and the spec's error registry.

### 4.5 Semantic analysis

- Scopes and symbol tables, plus local type inference, exactly as the spec defines them.
- Structs, methods, enums with payloads, exhaustive `match`, optional and result types (as decided), and lists.
- Generics are handled by **monomorphization** (one specialised copy per concrete type), planned in sema and performed while lowering.
- Tensor, `grad`, `model` and `par for` syntax: **parse and type-check only**. Using them at runtime gives a clear compile error, "E04xx: not supported until Phase 4". Document this.

### 4.6 SIR and C code generation

- **SIR:** typed, flattened, SSA-like temporaries with explicit basic blocks and jumps. Lowering removes high-level constructs (`match` becomes switches and branches, methods become functions with `self`, generics are monomorphized).
- **Type mapping:**
  - `i8` to `i64` → `int8_t` to `int64_t`
  - `u8` to `u64` → `uint8_t` to `uint64_t`
  - `f32` → `float`, `f64` → `double`, `bool` → `bool`
  - `str` → `{ const char* ptr; int64_t len; }` (UTF-8)
  - structs → C structs
  - enums → a tagged union (`tag` plus `union`)
  - lists → one contiguous dynamic array struct per element type (`ptr`, `len`, `cap`)
- **Naming:** mangle every symbol as `sct_<module>_<name>[_<type-args>]`, so nothing collides with C keywords or the C runtime.
- **Generated C must:** compile cleanly with `-std=c11 -Wall -Wextra -Werror` on clang, gcc and zig cc; avoid undefined behaviour (use checked helpers where needed); be readable, with `#line` directives available behind a `--debug-lines` flag.
- **Build modes:**
  - **Debug** (the default for `run`): `-O0 -g`. Checks overflow (via `__builtin_*_overflow`), bounds and division by zero, and raises runtime errors E05xx with the source location.
  - **Release** (`--release`): `-O3 -march=native`. Decide the release safety policy yourself and log it (recommended: keep bounds and division checks on, turn overflow checks off with wrapping semantics documented, and offer `--unchecked` for benchmarks only).
- **Memory in v0.1:** an arena allocator (bump allocation, freed at program exit), documented as temporary. Phase 3 replaces it with Atom Economy. Write that clearly in `docs/compiler-architecture.md`.

### 4.7 Runtime (`runtime/scepter_rt.c`)

The runtime is small and portable C11:
- printing for every primitive and for strings
- string operations as specified
- list growth
- `sct_panic(code, msg, file, line, col)`, which exits with 70
- arena allocation
- checked-arithmetic helpers

The compiler embeds the runtime source (`include_str!`) and writes it next to the generated C, so no separate install is needed.

## 5. Milestones (execute in order)

| # | Milestone | Done when |
| --- | --- | --- |
| P2-M0 | **Gate and setup:** Section 1 gate; workspace and crates; CI matrix (Linux and Windows) building the compiler; C-compiler detection; `tasks.py` tasks `compiler-test`, `conformance`, `bench` | Empty pipeline builds; CI green; `scepter --version` works |
| P2-M1 | **Syntax:** lexer and Pratt parser in Rust, AST with spans, recovery, diagnostics renderer | Snapshot tests (insta) for tokens and AST of all 20 examples; lexer and parser error tests match the registry |
| P2-M2 | **Sema:** resolver, types, inference, structs, enums, match exhaustiveness, generics plan, E03xx and E04xx | `scepter check` matches the prototype's diagnostics (code and location) on all error examples, plus 30 or more focused tests |
| P2-M3 | **SIR and lowering:** IR design, lowering, `--dump-sir`, simple passes (constant folding, dead-block removal) | SIR snapshots for examples 01 to 10; an IR validator runs after every pass |
| P2-M4 | **C backend, core:** ints, floats, bools, functions, recursion, control flow, `print`, debug checks | Examples 01 to 10 compile and run correctly; differential test vs the prototype passes |
| P2-M5 | **C backend, data:** structs, methods, enums and `match`, lists, strings, optional and result types, monomorphized generics, arena allocation | Examples 11 to 19 pass; differential tests pass; generated C compiles warning-free on clang, gcc and zig cc |
| P2-M6 | **Driver polish:** build cache, `--release`, `--cc`, `--keep-c`, `--debug-lines`, the tensor-syntax policy, cross-platform fixes | All 20 examples pass on Linux and Windows CI; the full conformance suite is green |
| P2-M7 | **Performance:** benchmark harness, C references, hyperfine runs, profiling, fixes (for example avoiding needless copies, inlining-friendly C, `restrict` where provably safe) | `bench/RESULTS.md` published with honest numbers; the 10% target met, or the gap explained with next steps |
| P2-M8 | **Release v0.1.0:** README quick start, architecture doc, CHANGELOG, `docs/phase2-report.md`, a devlog 003 draft, tag plus GitHub release | All Section 2 exit criteria ticked; tag pushed; release created |

**If time or usage runs short,** cut in this order: optional SIR passes, then `--debug-lines`, then zig cc and cl support (keep clang and gcc). **Never cut** correctness, the differential tests, diagnostics parity or honest benchmarks.

## 6. Testing strategy

- **Unit tests** in each crate.
- **Snapshot tests** (`insta`) for tokens, AST, types, SIR and the generated C of the examples. Commit the reviewed snapshots.
- **Conformance:** extend `tools/sct_test.py` with `--backend proto|native`. `python tasks.py conformance` runs both backends on `examples/` and `tests/conformance/` and requires identical output.
- **Focused tests:** add at least 60 small `.sct` programs in `tests/conformance/`, covering precedence, scoping, shadowing (as decided), recursion depth, integer edges (min and max, overflow in debug), float formatting, string escapes, list bounds, every `match` case, and generic instantiation.
- **Robustness:** parse every file in `tests/` with a random byte flipped in it (a simple mutation test, 200 cases, seeded). The compiler must never crash or hang; it either reports diagnostics or succeeds.
- `python tasks.py check` runs fmt-check, clippy with `-D warnings`, all Rust tests, prototype tests and conformance. It must be green at the end of every milestone.

## 7. Documentation outputs

- `README.md`: what Scepter is, its current status (v0.1), and a 5-line quick start (install Rust, a C compiler, `cargo install --path compiler/scepter-driver`, `scepter run "examples/01_hello.sct"`).
- `docs/compiler-architecture.md`: the pipeline diagram (text), each crate's job, SIR design, C mapping tables, the runtime, memory (arena now, Atom Economy in Phase 3), and how to add a feature end to end.
- `docs/phase2-report.md`: what was built, the decisions, benchmark results, what's not done and why, and recommendations for Phase 3.
- `docs/study/phase2-M<N>.md`: one short note per milestone covering how it works, the key ideas, and 3 things to try.
- `CHANGELOG.md`: the v0.1.0 entry.
- `devlog/003-*.md`: a draft ("Scepter compiles to native code"), honest, with real numbers. Leave it as `draft: true`; Aaron publishes it.

## 8. Final output

When P2-M8 is done, post **one** final summary:

1. The exit-criteria table (✅ or ❌ per line)
2. Benchmark table: Scepter vs C for fib and matmul, with times and the percentage difference
3. Every decision made in Phase 2 (one line each)
4. Test counts and CI status (Linux and Windows)
5. Links: release, README, architecture doc, report
6. The recommended first steps for Phase 3 (LLVM backend and the Atom Economy memory model)

## 9. Do NOT

- Don't ask questions or wait for approval (Section 0).
- Don't change the language silently. Spec changes need a decision log entry, plus matching updates to the spec, prototype and compiler.
- Don't add dependencies outside Section 3 without logging why.
- Don't fake, skip or weaken tests to get green. Don't publish benchmark numbers you didn't measure.
- Don't start Phase 3 work (LLVM, Atom Economy, tensors at runtime). Put ideas in `docs/ideas.md`.
- Don't force-push, rewrite pushed history, or delete anything on GitHub.
- Don't make system-wide or admin installs.
