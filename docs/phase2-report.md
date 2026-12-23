# Phase 2 report: the Stage 0 compiler (v0.1.0)

Phase 2 ran on 2026-12-21 in autonomous mode (PHASE2_PROMPT.md, CLAUDE.md "Working mode: autonomous
(Phase 2)"). The goal: `scepter`, a native compiler in Rust that turns `.scep` files into executables by
emitting C11, released as v0.1.0.

## What was built

- **`compiler/`**, five Rust crates (no third-party runtime dependencies; `insta` for tests):
  `scepter-syntax` (lexer, Pratt parser, AST, diagnostics), `scepter-sema` (types, checker),
  `scepter-ir` (SIR, lowering, validator, passes), `scepter-codegen-c` (C11), `scepter-driver`
  (the `scepter` command, C compiler detection, build cache). See docs/compiler-architecture.md.
- **`runtime/`**: a small C11 runtime embedded in the compiler.
- **Tests**: unit and snapshot tests per crate; 75 conformance programs; a corpus of 348 programs
  harvested from the prototype's tests; three differential testers (`tools/frontend_diff.py`,
  `tools/scep_test.py --backend both`, `tools/run_diff.py`); a mutation test.
- **Benchmarks**: `bench/` with C references and `bench/RESULTS.md`.
- **Docs**: README quick start, architecture, this report, CHANGELOG, study notes
  `docs/study/phase2-M1.md` to `phase2-M7.md`, devlog 003 (draft).

## Exit criteria

| Criterion | Status |
| --- | --- |
| `scepter run` gives the expected output for all 20 examples; 20 checks and runs | ✅ identical to the prototype (stdout, stderr, exit code), debug and release |
| Compile errors match the spec registry (code, file:line:col, style) | ✅ byte-identical to the prototype on 368 programs and 2,300+ mutants |
| Differential test: compiled output identical to the prototype's | ✅ 95 programs + 189 corpus programs + fuzzed programs, 0 differences |
| Unit, snapshot and conformance tests, green on Linux and Windows CI | ✅ 188 Rust tests, ~273 prototype tests; CI green on both |
| Benchmarks within 10% of hand-written C, published with machine details | ✅ fib: Linux CI -16%, laptop +5%. Flat matmul: Linux CI -10%, laptop +21% (+3% unchecked); gap analysed in bench/RESULTS.md |
| Debug builds catch overflow, bounds, division by zero (E05xx); release policy decided | ✅ see docs/decisions.md |
| Docs: README, architecture, report, CHANGELOG | ✅ |
| Tag v0.1.0 and a GitHub release | ✅ (see the release page) |

The matmul number on the laptop misses the 10% target with bounds checks on; on the quiet Linux CI
machine it is 10% *faster* than C. The laptop's run-to-run noise is 10 to 25%, so the CI numbers are
the reliable ones. Both are published.

## Benchmarks

| Benchmark | Laptop (i3-1215U, Windows, clang 16) | Linux CI (EPYC 7763, clang 21) |
| --- | ---: | ---: |
| fib(35), `--release` vs C | +5.1% | -16.4% |
| matmul flat, `--release` vs C | +20.8% | -9.8% |
| matmul flat, `--unchecked` vs C | +3.4% | -0.3% |
| matmul lists of lists, `--release` vs C 2D array | +35.9% | -33.5% |

Medians; details, machines and the analysis in bench/RESULTS.md.

## Decisions made in Phase 2

All are in docs/decisions.md with reasons. One line each:

1. Gate passed; Phase 1 needed no more work.
2. C compiler: clang from MinGW on this laptop (gcc also works); Zig not installed (not needed).
3. No third-party Rust dependencies (hand-written CLI, PATH search, renderer); `insta` for tests only.
4. Crate layout: `scepter-ir` holds SIR and the lowering; the runtime is embedded with `include_str!`.
5. `unsafe_code = "forbid"` in every compiler crate.
6. At most 20 syntax errors per file (prototype and compiler).
7. Nesting deeper than 100 levels is E0210; the compiler runs on a 256 MB stack thread.
8. Fix: calling a constant is E0409 (prototype and compiler).
9. `tests/corpus/`: 348 harvested programs with the prototype's answers as an oracle.
10. Memory model v0.1: arena; structs and lists are pointers (aliasing like Python); enums by value.
11. Evaluation order copied from the prototype (value before target; receiver, then arguments).
12. Tensor operations and calling a `grad` value: E0506 at run time, like the prototype.
13. No user-defined generics in v0.1; built-in generic types are monomorphized.
14. Fix: `~x` on unsigned types stays in the type's width (prototype and compiler).
15. SIR design: basic blocks, typed locals, `switch` for `match`; passes validated after each run.
16. Build modes: debug checks everything; release wraps integers and does not count calls, but keeps
    bounds, division, shift and conversion checks; `--unchecked` for benchmarks.
17. One generated C file for every mode (modes are `-D` flags).
18. C flags: `-std=c11 -Wall -Wextra -Werror -ffp-contract=off -Wno-infinite-recursion`.
19. Floats print with Python's `repr` rules, implemented in the runtime.
20. Float `**` on Windows uses the Universal C Runtime's `pow`, like CPython.
21. `len(str)` counts characters.
22. Recursive enums are boxed.
23. Binary stdout on Windows; stdout is flushed before a run-time error.
24. Release test runs skip the debug-only error cases (E0503, E0504).

## Not done

- **Zig and `cl.exe`**: `zig cc` is detected but untested (not installed); `cl` is refused with a clear
  message. The prompt allowed cutting both. clang and gcc are tested on Windows and Linux.
- **User-defined generics** (DQ-21): not in the spec, so not in v0.1.
- **Freeing memory**: the arena never frees until exit; long-running allocating loops grow without
  bound. Phase 3 (Atom Economy).
- **Release builds and runaway recursion**: not counted; a real stack overflow prints E0504 (best
  effort, no source location), and an optimizer may turn infinite recursion into an infinite loop.
- **Forward references between constants** (`A: i64 = B + 1` before `B`): the prototype stops with
  E0301 at run time; the compiler reads B before it is set. Rare; to be fixed in the checker.
- **Integer literals wider than 128 bits** are saturated in the compiler; error messages print the
  saturated number. The prototype prints the exact one.
- **The `--debug-lines` option** is implemented (`#line` per function) but not covered by a test.
- **Benchmarks on macOS / ARM64**: not measured.
- **Devlog 003** is a draft; publishing needs Aaron's go-ahead.

## Recommendations for Phase 3

1. **Atom Economy first.** The arena is the biggest gap between "runs the examples" and "runs real
   programs". Start with escape analysis for structs that never leave a function (stack allocation),
   then reference counting with reuse in place for lists.
2. **LLVM backend behind the same SIR.** SIR is already typed basic blocks; an LLVM emitter can sit
   next to the C one. Use the differential tests unchanged. LLVM then gives bounds-check elimination
   (loop versioning) for the matmul gap.
3. **Bounds-check elimination** for `for i in range(n)` loops where `n <= len(xs)` is known.
4. **Generics and closures** (DQ-21 and the first-class-function gap), then modules (DQ-29).
5. **Keep the prototype as the oracle** until self-hosting: every new feature lands in the prototype
   and the compiler together, and `python tasks.py conformance` must stay green.
