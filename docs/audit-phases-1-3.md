# Audit of Phases 1 to 3

Made on 2026-12-22, before Phase 4. Each row names what proves it; `check` is `python tasks.py check` on
the working tree of this audit (it includes the gaps closed after v0.2.0, see docs/phase3-report.md).

| Phase | Exit criterion | Evidence | |
| --- | --- | --- | --- |
| 1 | Syntax spec frozen (v0, later v0.2) | docs/syntax-spec-v0.md | ✅ |
| 1 | Every design question decided, or deferred with a reason | docs/design-questions.md (DQ-01 to DQ-45), docs/decisions.md | ✅ |
| 1 | The 20 examples pass | `check`, step "examples" | ✅ |
| 1 | docs/phase2-handoff.md | the file | ✅ |
| 2 | Tag v0.1.0 and a GitHub release | `git tag`, `gh release list` | ✅ |
| 2 | The compiler passes all examples | `check`: tools/scep_test.py on both back ends | ✅ |
| 2 | Differential test, prototype against native | `check`: scep_test.py --backend both, tools/run_diff.py | ✅ |
| 2 | Diagnostics parity | `check`: tools/frontend_diff.py with 150 mutated programs | ✅ |
| 2 | Measured fib and matmul numbers | bench/RESULTS.md | ✅ |
| 2 | docs/phase2-report.md | the file | ✅ |
| 3 | Tag v0.2.0 and a GitHub release | `git tag`, `gh release list` | ✅ |
| 3 | Atom Economy in place, the arena gone | runtime/scepter_rt.c (no arena), docs/memory-model.md | ✅ |
| 3 | Zero leaks | leak tracker in every debug run; ASan and LSan job in CI | ✅ |
| 3 | The cycle collector works | tests/memory/14 to 22, tools/rc_fuzz.py | ✅ |
| 3 | Standard library and its docs | stdlib/std/, docs/stdlib/, tests/stdlib/ | ✅ |
| 3 | Modules | tests/modules/ | ✅ |
| 3 | LLVM output identical to C output | tools/backend_diff.py: 324 of 324 runs | ✅ |
| 3 | The aliasing rule | compiler/scepter-vizier/src/loops.rs, tools/alias_test.py, tools/loop_fuzz.py | ✅ closed in this audit |
| 3 | SIMD `vec` and `par for` | tests/native/, tests/par/ | ✅ `vec` closed in this audit |
| 3 | Benchmarks published | bench/RESULTS.md | ✅ published; the target is missed (below) |
| 3 | memory-model, atom-economy-report, phase3-report | the files in docs/ | ✅ |
| all | `check` green locally | run of this audit | ✅ |
| all | Latest CI run on main green | run of `e512a3e`: Linux, Windows, sanitizers | ✅ |
| all | PROGRESS.md and decisions.md match the code | read against the tree | ✅ |

## What the audit fixed

1. **Aliasing** was not implemented: now proven by loop guards, with a loop that vectorizes only because
   of the proof.
2. **SIMD `vec`** had been moved to Phase 4: implemented.
3. **The race checker accepted a race** (`out[i] = out[i - 1]`): now E0415 in both checkers, and lists that
   are the same object at run time make the loop run on one thread.
4. **"Freed where it dies"** was not true: locals were freed at the end of the function. They are freed
   after their last use now; binary_trees peaks at 22.7 MB instead of 38.7 MB.
5. **ThreadSanitizer** had never been run: it found the runtime's own counters shared between threads.
   Fixed, and a CI step added.
6. **Peak memory against C** was not measured: it is part of the benchmark table now.
7. `PHASE2_PROMPT.md` and `PHASE3_PROMPT.md` were tracked in the public repository: untracked. They
   stay in the history of the repository, which is never rewritten.

8. **Found later in Phase 4**: two bugs in the memory passes could free a value too early (CHANGELOG, 0.3.0). The
   RC fuzzer had not produced the pattern. Fixed, with tests/memory/23 to 25.

## Not met, documented, not blocking Phase 4

- **Benchmark target of Phase 3** (geometric mean within 10% of C, none over 1.5x): 1.09x on the C back
  end, 1.11x on LLVM (they were 1.45x and 1.41x at v0.2.0). word_freq stays at 1.7x: it builds a list of
  400,000 words where the C program counts while it scans (bench/RESULTS.md).
- The smaller items under "Not done" in docs/phase3-report.md (f-strings, dict literals, `map`/`filter`,
  LLVM debug info, the LLVM back end on the Windows CI runner).
