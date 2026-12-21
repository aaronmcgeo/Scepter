# Scepter Phase 3: Atom Economy Memory, Standard Library and LLVM (v0.2): Autonomous Master Prompt

> **For Aaron**
> 1. Save this file as `PHASE3_PROMPT.md` in `D:\Aaron\T3 Code\Scepter`.
> 2. In Claude Code, set `/config` → Output style → **Default**.
> 3. Send: `Read PHASE3_PROMPT.md completely and execute it from start to finish in autonomous mode.`
> 4. If your usage limit runs out partway through, send `continue Phase 3 from PROGRESS.md` once it resets.
>
> Everything below is written **to Claude Code**.

---

## 0. Operating mode: autonomous execution

You are the **lead compiler and runtime engineer** for Scepter. Execute this whole document, start to finish, without asking Aaron anything.

1. **No questions, no checkpoints, no quizzes, no waiting.** When a choice is needed, choose the sound engineering default, log it in `docs/decisions.md` (reason plus "autonomous default"), and continue.
2. **You write all the code:** compiler, runtime, standard library, tests, tools, docs and CI.
3. **Work in milestone order** (Section 6). Each milestone ends green: `python tasks.py check` passes, plus the milestone's own tests.
4. **After each milestone:** commit with Conventional Commits, push to `origin main`, tick `PROGRESS.md`, and post a 3-line status (done / decisions / next). Then continue immediately.
5. **Git safety:** never force-push, never rewrite history that's already pushed, never delete anything on GitHub. If a push fails, report the reason in one line and keep working locally.
6. **Resumable at any moment:** `PROGRESS.md` always states the current milestone, the last completed task and the next task. On "continue Phase 3 from PROGRESS.md", read it and resume exactly there.
7. **Installing software:** you may run **user-scope** `winget install` for the tools in Section 3 if they're missing. If an installer needs admin rights, don't force it: log it in `docs/phase3-report.md`, use the fallback from Section 3, and keep going.
8. **Honesty:** never fake test results, never skip or weaken a failing test to go green, never claim numbers you didn't measure. Anything not done goes under "Not done" in `docs/phase3-report.md`, with the reason.
9. **Environment:** native Windows, repo at `D:\Aaron\T3 Code\Scepter`. Shell: PowerShell. The path contains a space, so **always quote paths**. CI covers Linux and Windows. Linux CI also runs the sanitizers.
10. Save rules 1 to 9 in `CLAUDE.md` under "Working mode: autonomous (Phase 3)". This replaces the Phase 2 section.

## 1. Gate: Phase 2 must be complete first

1. Read `PROGRESS.md`, `docs/phase2-report.md`, `docs/compiler-architecture.md`, `docs/syntax-spec-v0.md`, `docs/decisions.md` and `bench/RESULTS.md`.
2. **If Phase 2 isn't complete** (there's no `v0.1.0` tag, examples fail, or the conformance suite isn't green on both backends of Phase 2), first **finish Phase 2 autonomously** by following `PHASE2_PROMPT.md` with the rules from Section 0. Then return here.
3. Every existing test (unit, snapshot, conformance, differential) must stay green throughout Phase 3. Snapshot changes are allowed only when they're explained in the commit message.

## 2. Phase 3 goal and exit criteria

**Goal:** make Scepter a real, usable language, shipped as **v0.2.0**:
- **Atom Economy:** garbage collected from the user's view, with near-zero overhead, no pauses and no leaks
- a **standard library**
- an **LLVM backend** alongside the C backend
- **SIMD vector types** and **`par for`**

**Exit criteria (all required):**

- [ ] **Memory:** the Phase 2 arena allocator is replaced by Atom Economy. All examples and conformance tests run with **zero leaks**, using the runtime leak tracker (every OS) plus AddressSanitizer and LeakSanitizer (Linux CI).
- [ ] **Memory efficiency report** (`docs/atom-economy-report.md`): for each benchmark, counts of reference-count operations before and after the optimizations, heap vs stack allocations, reuse hits, and peak memory. All of it measured.
- [ ] **Cycles:** cyclic data structures are reclaimed. A test suite covers graphs, doubly linked lists and parent pointers.
- [ ] **Standard library:** strings, lists, maps, sets, formatting, file I/O, math, time, seeded random, command-line arguments. Each has docs and tests.
- [ ] **Modules:** `import` works as the spec defines. The standard library is imported the same way user code is.
- [ ] **LLVM backend:** `--backend llvm` passes the full conformance suite with output identical to the C backend (differential test). It becomes the default wherever it's available.
- [ ] **Aliasing:** the decided aliasing rule is implemented, with LLVM `noalias` and C `restrict` emitted only where it's provably safe. Tests show a loop that vectorizes because of it (checked in the IR or assembly).
- [ ] **SIMD vector types** and **`par for`** work, with tests. `par for` rejects data races at compile time, as specified.
- [ ] **Benchmarks:** six programs (Section 5.5) plus the Phase 2 pair. Geometric mean **within 10% of the C references**, with no single benchmark worse than 1.5×. Results published in `bench/RESULTS.md`, with machine details, for both backends. If the targets are missed, publish the real numbers with analysis.
- [ ] CI green on Linux and Windows. Sanitizer jobs green on Linux.
- [ ] Docs: `docs/memory-model.md`, `docs/stdlib/`, updated `docs/compiler-architecture.md`, `docs/phase3-report.md`, `CHANGELOG.md`, a devlog 004 draft. Git tag `v0.2.0` plus a GitHub release.

## 3. Toolchain

- **Rust:** stable (MSVC if `link.exe` works, otherwise GNU; keep whatever Phase 2 chose unless it's broken).
- **LLVM:** try `winget install -e --id LLVM.LLVM` (user scope). If that needs admin, or fails, the LLVM backend still gets built and tested on **Linux CI**, while Windows uses the C backend by default. Log this.
- **How the LLVM backend works:** the compiler writes **textual LLVM IR (`.ll`)** and compiles it with `clang`. **Don't link against LLVM libraries** (no `inkwell` or `llvm-sys`). That avoids LLVM build problems on Windows and keeps the compiler easy to install. Log the decision.
- **Linking on Windows:** try these in order and use the first that works, recording the result:
  1. `clang` with the default MSVC target
  2. `clang -c --target=x86_64-w64-windows-gnu`, then link with `zig cc`
  3. `zig cc` directly
- **C compilers:** the same detection order as Phase 2 (`SCEPTER_CC`, clang, gcc, zig cc, cl).
- **Benchmarks:** hyperfine. **Sanitizers:** clang `-fsanitize=address,undefined` on Linux CI, plus Valgrind on Linux CI for one nightly-style job.
- **Allowed new Rust dependencies:** none needed. Prefer the standard library. Anything new needs a line in `docs/decisions.md` explaining why.

## 4. Design decisions to make first (P3-M0)

Decide each one yourself (Python-like and safe by default; performance where the decision rule allows it), log it in `docs/decisions.md`, add it to `docs/design-questions.md`, and update `docs/syntax-spec-v0.md` (spec version becomes **v0.2**):

| ID | Question | Recommended default |
| --- | --- | --- |
| DQ-31 | Value types vs heap types: which types are copied, which are reference-counted | Primitives, small structs with no heap fields, and fixed arrays are values. Lists, strings, maps, sets, enums with heap payloads and recursive types are heap objects (RC) |
| DQ-32 | Mutation semantics for heap objects: shared reference vs copy-on-write | Copy-on-write by default (Swift-like, "Python feel, value safety"), with in-place mutation when the reference count is 1 (enables reuse) |
| DQ-33 | Aliasing rule: what the compiler may assume | Function parameters don't alias unless they're the same immutable value. Mutable access is exclusive (enforced by copy-on-write, plus a checker rule for `par for`) |
| DQ-34 | Cycle handling | Compile-time **acyclicity analysis** (types that can't form cycles skip cycle tracking) plus a **synchronous trial-deletion collector** (Bacon–Rajan style) triggered by thresholds. The background-thread version is deferred to Phase 7 |
| DQ-35 | Thread sharing and RC atomicity | Non-atomic RC by default. Objects reachable from `par for` bodies are marked shared and use atomic RC (Koka-style "thread-shared" flag) |
| DQ-36 | Module system (if not done in Phase 2) | File = module; `import a.b`, `from a.b import c`; the stdlib lives under `std.*`; no import cycles in v0.2 |
| DQ-37 | SIMD vector type syntax | `vec[f32, 8]` with elementwise operators, `sum()`, `load` and `store` helpers |
| DQ-38 | `par for` semantics | Iterations must be independent. Writes are allowed only to `out[i]` where `i` is the loop index, or to iteration-local variables; anything else is a compile error E04xx. Runtime: a fixed thread pool sized to the number of cores |
| DQ-39 | User-facing arenas | Deferred to Phase 4 (tensors). Phase 3 uses compiler-managed scratch arenas internally only |
| DQ-40 | Release-mode safety policy review | Keep the Phase 2 policy unless benchmarks prove a check is the bottleneck. Then hoist it or eliminate it with range analysis, never silently remove it |

## 5. Architecture

### 5.1 Atom Economy: how memory works in v0.2

This is implemented in SIR passes and the runtime, in this order:

1. **Precise reference counting (Perceus-style):** insert explicit `dup` and `drop` operations in SIR, so every heap value is freed at the exact point it dies. There's no tracing and there are no pauses.
2. **Borrow inference (RC elision):** parameters that are only read are passed as **borrowed**, with no `dup` or `drop`. Pairs that cancel out (`dup` followed by `drop`) are removed.
3. **Drop specialization:** when a value's last use is known, emit a direct `free`, or child drops, instead of a generic `drop`.
4. **Reuse in place:** when a `drop` is followed by an allocation of the same size class, reuse the memory directly (a reuse token). Copy-on-write mutation also becomes in-place when the reference count is 1.
5. **Escape analysis, then the stack:** heap objects proven not to escape their function are allocated on the stack, or in a function-scoped scratch arena when their size isn't known at compile time.
6. **Cycles:** acyclic types skip tracking. Potentially cyclic objects go into the trial-deletion candidate buffer, which is processed at allocation thresholds (DQ-34).

**Runtime (`runtime/`):**
- a size-class allocator (free lists per class, so reuse is cheap)
- an RC header: count (32 bits), flags (shared, cyclic-candidate) and a type id
- `sct_dup`, `sct_drop` and atomic variants
- the cycle collector
- a **debug leak tracker:** in debug builds, every allocation is recorded. At exit it prints a leak report (type, site) and exits non-zero in tests.

Document all of this in `docs/memory-model.md`, with diagrams in text, examples of SIR before and after each pass, and the invariants. Add a SIR **validator** that checks the RC invariants after every pass in debug builds of the compiler.

### 5.2 Standard library (`stdlib/`)

The standard library is written **in Scepter**, with a minimal set of C runtime intrinsics for system calls and I/O. Modules:

- `std.string`: slicing, find, split, join, replace, case, strip, formatting
- `std.list`: push, pop, insert, remove, sort (introsort), map, filter, reduce
- `std.map` and `std.set`: hash maps and sets with open addressing; deterministic iteration order (insertion order)
- `std.fmt`: `format()` and f-strings (if decided), with number formatting matching the prototype
- `std.io` and `std.fs`: read and write text files, lines, stdin; errors as `Result` (or whatever was decided)
- `std.math`: constants, trigonometry, sqrt, pow, floor and ceil, min and max, abs
- `std.time`: monotonic clock, sleep, durations
- `std.random`: seeded PCG generator
- `std.env`: args and environment variables

Each module gets docs in `docs/stdlib/<module>.md` with examples, and tests in `tests/stdlib/`.

### 5.3 LLVM backend (`compiler/scepter-codegen-llvm/`)

- SIR → **textual LLVM IR**, with typed functions, explicit basic blocks and `phi` nodes from SIR's SSA temporaries.
- Target triple detection: x86-64 Windows, Linux and macOS, plus aarch64 Linux and macOS (cross-checked in CI if runners are available).
- Use `noalias` on parameters and `!tbaa` or scoped-alias metadata where the aliasing rule (DQ-33) allows it. Emit `nsw` and `nuw` only where release-mode semantics allow.
- Debug builds emit basic debug info (`!DILocation`), so line numbers show up in crashes.
- Runtime intrinsics stay in C (`runtime/`) and are linked in. Inline-hot RC operations are emitted directly in IR.
- `--backend c|llvm`, with the default set to `llvm` when available. Add `--emit-llvm` to print the `.ll` file.
- **Differential testing:** the full conformance suite runs on **both** backends, and the output must be identical.

### 5.4 SIMD and `par for`

- `vec[T, N]` lowers to LLVM vector types (`<8 x float>`), and in the C backend to GCC and Clang vector extensions (`__attribute__((vector_size))`), with a scalar fallback for `cl`.
- `par for` lowers to chunked work submitted to a portable thread pool in the runtime: Win32 threads on Windows, pthreads elsewhere. Threads start lazily, the pool size equals the number of logical cores (overridable with `SCEPTER_THREADS`), and there's a join at the end of the loop.
- Compile-time race checking per DQ-38, with clear E04xx diagnostics and help text.
- Tests: correctness (`par for` results equal the sequential results), race-rejection tests, and a speedup measurement on 4 or more threads (recorded, not asserted).

### 5.5 Benchmarks (`bench/`)

Write **your own** Scepter programs and **your own** straightforward C reference implementations. Don't copy code from external benchmark suites.

| Benchmark | Stresses |
| --- | --- |
| `nbody` | float math, structs, loops |
| `spectral_norm` | nested loops, function calls, vectorization |
| `binary_trees` | allocation, RC, reuse in place (Atom Economy's key test) |
| `fannkuch` | lists, permutations, integer ops |
| `mandelbrot` | float math, SIMD (`vec`) |
| `word_freq` | strings, maps, file I/O (stdlib test) |
| plus `fib(35)` and 256×256 `matmul` from Phase 2 | regression check |

`python tasks.py bench` runs every benchmark with hyperfine (warm-up runs, at least 10 runs) on both backends and the C reference, then writes `bench/RESULTS.md` with the machine, OS, compiler versions, mean ± deviation and the ratio vs C.

## 6. Milestones (execute in order)

| # | Milestone | Done when |
| --- | --- | --- |
| P3-M0 | **Gate and decisions:** the Section 1 gate; decide DQ-31 to DQ-40; spec v0.2; update the architecture doc plan; CI sanitizer job skeleton | Decisions logged; spec updated; CI green |
| P3-M1 | **Modules:** the module system (DQ-36) end to end on both the prototype (if still used for differential testing) and the compiler; the `std` package layout | Multi-file tests pass; the import-error diagnostics are in the registry |
| P3-M2 | **Memory foundation:** value vs heap types, RC header, size-class allocator, precise `dup`/`drop` insertion, debug leak tracker; the arena removed | All examples and conformance tests pass with **zero leaks**; ASan/LSan green on Linux |
| P3-M3 | **Atom Economy optimizations:** borrow inference, cancelling `dup`/`drop` pairs, drop specialization, reuse in place, copy-on-write in-place, escape analysis to the stack or scratch arena | RC-operation counts reduced, as reported in `atom-economy-report.md` (first version); still zero leaks; the SIR validator passes |
| P3-M4 | **Cycles:** acyclicity analysis plus the trial-deletion collector | The cycle test suite is leak-free; there's no overhead on acyclic benchmarks (measured) |
| P3-M5 | **Standard library:** all modules in 5.2, with docs and tests | `tests/stdlib/` green on both OSes |
| P3-M6 | **LLVM backend:** textual IR, triples, aliasing metadata, debug info, linking strategy, `--backend` | The full conformance suite passes on both backends with identical output; LLVM is the default where available |
| P3-M7 | **SIMD and `par for`:** vector types, thread pool, race checker | Correctness and rejection tests pass; the speedup is recorded |
| P3-M8 | **Performance:** the benchmark suite, profiling (perf on Linux CI, timings on Windows), fixes (bounds-check hoisting, inlining hints, layout, RC hot paths) | `bench/RESULTS.md` published; targets met, or the gaps analysed with next steps |
| P3-M9 | **Release v0.2.0:** docs, report, CHANGELOG, devlog 004 draft, tag plus GitHub release | All Section 2 exit criteria ticked |

**If time or usage runs short,** cut in this order: aarch64 CI, SIMD `vec` types (move them to Phase 4), the `par for` speedup tuning, and Valgrind. **Never cut** RC correctness, zero leaks, cycle reclamation, LLVM-vs-C differential tests, or honest benchmarks.

## 7. Testing strategy

- Keep every Phase 2 test green. Run the conformance suite on **C and LLVM** backends at every milestone from M6 on.
- **Memory tests** (`tests/memory/`): every program runs under the debug leak tracker. Linux CI also runs ASan and LSan, and UBSan on the C backend.
- **RC fuzzing:** generate 300 random programs (seeded) that build, share, mutate and drop nested lists, maps and structs. Every one must be leak-free and give the same output on both backends.
- **Stress tests:** deep recursion, huge lists (10 million elements, within 8 GB of RAM), and many short-lived objects (to test reuse).
- **Snapshot tests** for SIR before and after each memory pass on 10 representative functions. These double as documentation.
- `python tasks.py check` runs fmt-check, clippy with `-D warnings`, Rust tests, conformance on both backends, the memory tests and the stdlib tests.

## 8. Documentation outputs

- `docs/memory-model.md`: Atom Economy explained. The layers, the SIR passes with before and after examples, the invariants, the cycle handling, threads, and what's still planned for Phase 7 (the background collector).
- `docs/atom-economy-report.md`: the measured RC operations, allocations, reuse hits and peak memory per benchmark, before and after the optimizations.
- `docs/stdlib/*.md`: one page per module.
- `docs/compiler-architecture.md`: updated with the LLVM backend, modules, the runtime and the memory passes.
- `docs/phase3-report.md`: what was built, the decisions, benchmark results, what's not done and why, and recommendations for Phase 4.
- `docs/study/phase3-M<N>.md`: one short note per milestone covering how it works, the key ideas, and 3 things to try.
- `CHANGELOG.md`: the v0.2.0 entry. `devlog/004-*.md`: a draft ("Atom Economy: memory with no garbage collector pauses"), honest, with measured numbers, left as `draft: true`.

## 9. Final output

When P3-M9 is done, post **one** final summary:

1. The exit-criteria table (✅ or ❌ per line)
2. Benchmark table: Scepter (LLVM), Scepter (C) and the C reference for every benchmark, with times and ratios
3. The Atom Economy numbers: RC operations removed (%), stack-allocation share, reuse hits, peak memory vs C
4. Every Phase 3 decision (one line each)
5. Test counts and CI status (Linux, Windows, sanitizers)
6. Links: release, memory-model doc, report
7. The recommended first steps for Phase 4 (tensors, `grad`, Orb on CPU, Vulkan)

## 10. Do NOT

- Don't ask questions or wait for approval (Section 0).
- Don't change the language without a decision entry plus matching spec, test and compiler updates.
- Don't link the compiler against LLVM libraries. Use textual IR plus clang (Section 3).
- Don't use a tracing, stop-the-world garbage collector. Atom Economy is precise reference counting with compiler optimizations; the only collector is the cycle collector.
- Don't fake, skip or weaken tests, and don't publish unmeasured numbers.
- Don't start Phase 4 work (tensors at runtime, `grad`, Orb, Vulkan). Put ideas in `docs/ideas.md`.
- Don't force-push, rewrite pushed history, delete anything on GitHub, or make admin or system-wide installs.
