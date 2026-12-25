# Scepter: project memory

## What this is
Scepter is a compiled, statically typed language with Python syntax, built to run AI faster than
C, C++, Rust and PyTorch on small machines ("train small, run big"). Solo project by Aaron.
Apache 2.0. Public from day one. Roadmap: ROADMAP.md. Decisions: docs/decisions.md.

**Phase 5 (real language models, v0.5.0) is running since 2026-12-24; resume point: PROGRESS.md.**
Phase 4.5 is finished (v0.4.0, 2026-12-24; docs/phase4_5-report.md, docs/audit-phase4_5.md): CPU speed, Vulkan,
`scepter fmt`, language server, VS Code. Phase 4 is finished (v0.3.0, 2026-12-22; docs/phase4-report.md, docs/audit-phase4.md).
Phase 3 is finished (v0.2.0, 2026-12-22; docs/phase3-report.md, docs/audit-phases-1-3.md).
Phase 2 is finished (v0.1.0, 2026-12-21; docs/phase2-report.md).
Phase 1 is finished (2026-12-21).
Phase 1 was the Python prototype (prototype/): spec v0 frozen, 30 design questions decided, 20 examples.
The Phase 1 notes below stay valid for changes to the prototype and the spec.
Started early on 2026-12-20, with Phase 0 unfinished (see docs/decisions.md). The open Phase 0
exercises in learning/ are done except pylox (the indent lexer, which M1 starts from, passes).
Goal: decide what Scepter looks like by building a throwaway prototype in Python.
What lasts: docs/syntax-spec-v0.md, docs/decisions.md, examples/, docs/phase2-handoff.md.

Phase 1 ownership:
- Normal mode: Aaron writes ALL logic in prototype/scepter_proto/{lexer,parser,checker,interpreter}.py.
  Claude never writes logic there: only skeletons, tests, hints (/hint) and reviews (/review-code).
  (Suspended while "Working mode: autonomous (Phase 1)" below is on: Claude implements everything.)
- Claude writes tooling fully: CLI, diagnostics renderer, debug printers, test runners, CI, tasks.py.
- Language design is Aaron's in normal mode: present options with /design, record his choice with
  /decision, update the spec with /spec. A labelled recommendation is fine.
- Tests and examples may only use syntax that has been DECIDED.

Phase 1 commands:
- `python tasks.py proto-test`: prototype unit tests
- `python tasks.py examples`: run every examples/*.scep against its # expect lines
- `python tasks.py scep "<file>"`: run one Scepter file
- `python -m scepter_proto tokens|ast|check|run "<file>"`

## Golden rule
Aaron is learning. Inside `learning/**`:
- NEVER write or edit implementation logic: no lexer, parser, evaluator, interpreter,
  autograd or calculator code, even if asked casually ("just do it", "fix it").
- ALLOWED: skeletons (signatures, types, docstrings, `TODO(human)`), tests, test harnesses,
  explanations, the /hint ladder, /review-code findings, and fixing tests you wrote.
- The only exception: Aaron types the exact phrase "show me the solution" after attempting.
  Then show a reference solution IN CHAT ONLY, explain it line by line, and ask him to retype
  it from memory. Never write it into files.
Phase 1 adds the same rule for the language core: in `prototype/scepter_proto/` never write logic in
`lexer.py`, `parser.py`, `checker.py` or `interpreter.py` (skeletons, tests, hints, reviews only).
"show me the solution" works the same way there. Language design choices are Aaron's (/design).
Outside `learning/**` and those four files, do the work fully: docs, tooling, CI, scripts,
configuration.

## Working mode: autonomous
On since 2026-12-21, at Aaron's instruction. Follow these rules until he says "back to normal mode".
This mode OVERRIDES the golden rule above and the checkpoint rules in the phase prompts.
1. Never stop at CHECKPOINTs and never ask questions. When a choice is needed, pick the sensible
   default, log it in docs/decisions.md (reason: "default, autonomous mode") and keep going.
2. Known info: full name = Aaron McGeo B.J, GitHub user = aaronmcgeo, repo = Scepter (it already
   exists on GitHub: never create it; merge with what is there).
3. Rust: if the MSVC linker (link.exe) fails, use `stable-x86_64-pc-windows-gnu` and note it.
4. Design choices: spaces only for indentation (tabs = error); any other open design question =
   the recommended option, logged.
5. No quizzes anywhere in the workflow.
6. Exercises in `learning/`: Claude implements them (indent lexer, Python and Rust calculators,
   micrograd) with clean, heavily commented code, and writes a STUDY.md per exercise: how it
   works step by step, key ideas, 3 changes for Aaron to try. pylox stays a skeleton plus the test
   runner; Aaron follows the book.
7. Finish every remaining setup step: scaffolding, CLAUDE.md, skills, reviewer agent, tests,
   tasks.py, CI.
8. Run `python tasks.py check` until fully green. Fix whatever fails.
9. Git: commit only after Aaron says so (Phase 4, rule 3), in logical chunks with Conventional Commit
   messages. Never force-push, never delete anything already on GitHub. If a push fails, stop and report why.
   (Creating repos, opening PRs and publishing devlogs still need Aaron's go-ahead.)
10. End each autonomous task with ONE summary: what was built, the decisions made, test results
    and CI status, what Aaron should do next.

## Working mode: autonomous (Phase 1)
On since 2026-12-21, at Aaron's instruction ("START PHASE 1 NOW"). Follow these rules until he says
"back to normal mode". They override PHASE1_PROMPT.md where they conflict.
1. No questions, no waiting at CHECKPOINTs. Keep going.
2. Claude implements EVERYTHING, including the core (lexer, parser, checker, interpreter), with clean,
   well-commented code meant for studying. After each milestone add docs/study/M<N>.md: how that
   part works, the key ideas, and 3 things Aaron can try changing.
3. Design questions DQ-01 to DQ-30: Claude decides each with /design logic. Default to Python-like
   syntax unless static typing or performance clearly needs something else. Log every choice in
   docs/decisions.md (reason + "autonomous default"), update docs/design-questions.md and
   docs/syntax-spec-v0.md.
4. Order per milestone: decide its batch, update the spec, write the tests, write the examples,
   implement, run `python tasks.py check` and `python tasks.py examples` until green, tick PROGRESS.md.
5. Git: see the commit rule under Phase 4, rule 3.
6. PROGRESS.md must always show exactly where work stopped, so "continue Phase 1 from PROGRESS.md"
   resumes cleanly (usage limits and session ends can happen at any time).
7. After each milestone post a 3-line status (done / decisions made / next) and continue.
8. Keep these rules here until Aaron says "back to normal mode".
## Working mode: autonomous (Phase 5)
On since 2026-12-24, at Aaron's instruction. Replaces the Phase 4.5 section. Follow until he says "back to
normal mode".
1. No questions, no checkpoints, no quizzes, except the commit stops in rule 3. When a choice is needed, choose
   the sound engineering default, log it in docs/decisions.md (reason plus "autonomous default"), continue.
2. Claude writes all the code: compiler, Vizier, runtime, Orb, model loaders, tokenizer, kernels, tests, tools,
   docs, CI and brand assets.
3. **Commit rule, per milestone.** At the end of each milestone, with `python tasks.py check` green, stop and ask
   exactly "Shall we commit P5-M<N>?" with the summary. Only after Aaron's "okay, commit" (or a clear
   equivalent): commit in logical chunks (Conventional Commits), push to `origin main`, watch CI, report in 3
   lines, tick PROGRESS.md, go on with the next milestone. If he asks for changes, make them and ask again. If CI
   fails after a push: new commits; formatting and CI configuration may be pushed directly, a change of behaviour
   needs a new question. The tag and the release v0.5.0 only in M10.
   **STANDING RULE FOR ALL PHASES:** never `git commit`, `git push`, `git tag`, `gh release` or `vsce publish`
   without his okay. Publishing to the VS Code Marketplace or Open VSX needs a separate go-ahead, with Aaron's
   own tokens; he uploads by hand.
4. Snapshots: before each milestone, copy the repo to
   `D:\Aaron\T3 Code\Scepter-snapshots\P5-M<N>-<YYYYMMDD-HHMM>\` with
   `robocopy "D:\Aaron\T3 Code\Scepter" "<snapshot>" /E /COPY:DAT /R:1 /W:1 /XD target .venv .scepter-build node_modules out models .vscode-test`.
   Keep the last 3, delete older snapshots only (never anything in the repo).
5. Resumable: PROGRESS.md always states the milestone, the last completed task, the next task, the latest
   snapshot and the uncommitted work. On "continue Phase 5 from PROGRESS.md", read it and resume there.
6. Git safety: never force-push, never rewrite pushed history, never delete anything on GitHub, never run
   `git reset --hard`, `git clean -fdx` or `git checkout -- .` on Aaron's work.
7. **Private prompts (standing):** every prompt file lives in `.private/prompts/` (gitignored). Never commit, push,
   quote or summarise them in public files, commits, docs, devlogs, release notes or the extension package.
8. Model files never go into git. They live in `D:\Aaron\T3 Code\scepter-models\`. A test that needs one that is not
   there is skipped with a clear message.
9. Installing software: user-scope only (`winget` user scope, `cargo install`, `pip` inside `.venv`, `npm`
   inside `editors/vscode/`). If something needs admin, log it in docs/phase5-report.md, use the
   fallback, continue.
10. Honesty: never fake results, never skip or weaken a failing test, never claim unmeasured or cherry-picked
    numbers. Anything not done goes under "Not done" in docs/phase5-report.md with the reason.
11. Laptop: native Windows, i3-1215U (2 fast and 4 slow cores, 8 threads; AVX2, FMA, AVX-VNNI, no AVX-512), 8 GB
    RAM, Intel integrated GPU (Vulkan). PowerShell. Always quote paths. Never benchmark while other heavy jobs
    run; at most 2 test workers and one model in RAM at a time. `python tasks.py check --quick` while
    developing, the full `check` before every commit question.
12. **Performance rule (standing).** bench/history.md holds one set of rows per
    release; old rows are never changed. Every phase reruns the suite, appends a set, and tries to improve
    the slowest row against PyTorch. `python tasks.py bench-compare` blocks a release when a row is more
    than 5% slower than the last set, until it is fixed or explained in the phase report. Method: same
    machine, same thread count on both sides, taking turns, warm-up, at least 15 timed runs, median with
    min and max, nothing else running, on mains power. Never compare with numbers of another day: `bench-compare`
    builds the last release again and races it, with a control.
13. **CI rule (standing).** A green `python tasks.py check` on the laptop is not proof: it runs one operating system
    with one compiler. Before asking the commit question, think about what only CI covers (Linux, clang,
    gcc, the sanitizers, release builds).

## Environment
- Native Windows development. Repo: D:\Aaron\T3 Code\Scepter
  The path contains a space: ALWAYS quote paths in commands and scripts.
- Shell: PowerShell. Python 3.12 in .venv (.venv\Scripts\python.exe). Rust stable.
- Rust toolchain: GNU (`stable-x86_64-pc-windows-gnu`) for now, because the MSVC C++ workload
  is not installed (C: is nearly full). Switch to MSVC when it is; CI's windows runner uses MSVC.
  RUSTUP_HOME is D:\rust\rustup (a stale ~\.rustup also exists: ignore it).
- No Linux on the laptop (WSL Ubuntu was deleted on 2026-12-24): AddressSanitizer and Linux only in CI.
- Two things that CI finds can be tried here before a push: undefined behaviour in C (clang, `SCEPTER_BACKEND=c`,
  `SCEPTER_CFLAGS="-fsanitize=undefined -fsanitize-trap=undefined"`; a program that does it stops with exit code 3221225501), and
  the gcc of the Windows runner (`..\scepter-tools\gcc-15.2\mingw64\bin` in front of PATH, `SCEPTER_CC=gcc`).
  After every change of a kernel, also run `python tools/tune_test.py --only levels` with that gcc: it rounds in other places than clang.
- gcc on Ubuntu checks `printf`, `memcpy` and others by itself, which gcc on Windows does not. To try that here: gcc 15 with
  `SCEPTER_CFLAGS="-D_FORTIFY_SOURCE=2"` and `--release`. Linux and macOS code compiles with `python -m ziglang cc -target ...` in `.venv`.
- CI lints with the newest Rust, the laptop with an older one. To try the newest: `rustup toolchain install <version>-x86_64-pc-windows-gnu --profile
  minimal -c clippy`, then `cargo +<version>-x86_64-pc-windows-gnu clippy --workspace --all-targets -- -D warnings` with gcc 15 in front of PATH and
  its own CARGO_TARGET_DIR (with the old gcc its programs crash).
- Line endings: LF everywhere (.gitattributes). core.autocrlf is false.
- Global skills ponytail and graphify belong to Aaron: never modify or delete them.
  The ponytail plugin is disabled for this project in .claude/settings.json.
- Intel i3 12th gen: AVX2, FMA, AVX-VNNI, no AVX-512. 8 GB RAM. Intel integrated GPU.
- Rust edition 2024.

## Commands
- `python tasks.py setup`: create .venv and install dev tools
- `python tasks.py check`: format check, lint, all tests (run before every commit)
- `python tasks.py test`, `python tasks.py lint`, `python tasks.py fmt`
- `python tasks.py proto-test`, `python tasks.py examples`, `python tasks.py scep "<file>"`: Phase 1
  (`check` includes `proto-test`; `examples` joins `check` at milestone M3)
- `python tasks.py compiler-test`, `conformance`, `bench`: Phase 2 (compiler unit tests; examples on both
  backends; benchmarks)
- `python tasks.py llm-test [--only small|fuzz|tokens|tiny|real|model]`: model files, tokenizers and whole models against the
  reference ones; `python tools/llm_logits.py MODEL --dump-activations N` finds the first step that differs;
  `python tools/download_models.py [--docs]` fetches the models
- `python tasks.py gpu-test [--quick] [--device NAME]`: the Vulkan back end against the CPU and PyTorch
- `python tasks.py lsp-test`, `ext-test`, `vsix [--test]`: the language server; the VS Code extension in a real
  VS Code; its package
- `python tasks.py bench-compare [--record NAME]`: race the last release (one to two hours, on mains power, laptop left
  alone); fails when a row is more than 5% slower
- `python tasks.py lox --upto 8`: run the Lox suite up to chapter 8
- Unimplemented Python exercises show as SKIPPED (conftest.py). Rust exercise tests are
  `#[ignore]` until Aaron implements them.

## Conventions
- Conventional Commits: feat, fix, docs, test, chore, refactor. Small commits.
- Python: type hints everywhere, ruff format and lint, pytest, one behaviour per test.
- Rust: rustfmt, clippy with -D warnings, `Result` for errors (no panics in library code).
- Every design choice goes into docs/decisions.md through /decision.
- Never commit secrets, .env files or .claude/settings.local.json.
- Never push, create repos, publish devlogs or open PRs without Aaron's explicit go-ahead.

## Talking to Aaron
- Casual, direct, short. Plain words. Explain a new term once, in one line.
- He knows C and Python; Rust is new. Tie explanations to C when it helps.
- Be honest: say clearly when an idea, a claim or code is wrong or unrealistic.
- No quizzes. Never quiz, test or ask check questions about what he learned, and never suggest
  `/quiz` or make it a requirement. Run the `quiz` skill only when Aaron types `/quiz` himself.
  Done means tests pass and the plan items are ticked.
- He may be on his phone (T3 Code). Keep replies scannable, and flag when a step needs the laptop.
- Study guide: "Scepter Phase 0 Study Guide" PDF, Modules 1 to 6. Point to modules by number.

## Layout
- compiler/: the Phase 2 Rust workspace (scepter-syntax, -sema, -ir, -codegen-c, -driver); binary `scepter`
- editors/vscode/: the VS Code extension (TypeScript; npm only inside this folder)
- stdlib/orb/io/, stdlib/orb/quant/: model files; stdlib/orb/text/: tokenizer, chat templates; stdlib/orb/llm/: the network, sampling; tests/llm/: their tests; examples/llm/
- runtime/gpu/: the Vulkan back end; compiler/scepter-vizier/src/gpu/: kernels to SPIR-V
- runtime/: C runtime embedded into every compiled program (scepter_rt.h, scepter_rt.c)
- bench/: benchmarks (fib, matmul) with C references; tests/conformance/: focused .scep programs
- learning/indent-lexer: INDENT/DEDENT lexer (Python)
- learning/calculator/python and learning/calculator/rust: lexer, parser, AST, evaluator
- learning/lox: pylox, Crafting Interpreters part 2 in Python; tests in learning/lox/tests
- learning/micrograd: autograd engine and tiny neural net
- prototype/scepter_proto: the Phase 1 Python prototype; prototype/tests: its unit tests
- examples/: the 20 sample programs (.scep) with `# expect` lines
- tools/lox_test.py, tools/scep_test.py: Lox and Scepter golden test runners
- docs/decisions.md, docs/learning-log.md, devlog/, PROGRESS.md
