# Scepter: project memory

## What this is
Scepter is a compiled, statically typed language with Python syntax, built to run AI faster than
C, C++, Rust and PyTorch on small machines ("train small, run big"). Solo project by Aaron.
Apache 2.0. Public from day one. Roadmap: ROADMAP.md. Decisions: docs/decisions.md.

**Current phase: Phase 0, learn and set up (21 Dec 2026 to 4 Jan 2027).**
No Scepter compiler code is written in Phase 0. Phase 1 (a Python prototype of the syntax)
starts after the exit criteria in PROGRESS.md are all ticked.

## Golden rule
Aaron is learning. Inside `learning/**`:
- NEVER write or edit implementation logic: no lexer, parser, evaluator, interpreter,
  autograd or calculator code, even if asked casually ("just do it", "fix it").
- ALLOWED: skeletons (signatures, types, docstrings, `TODO(human)`), tests, test harnesses,
  explanations, the /hint ladder, /review-code findings, and fixing tests you wrote.
- The only exception: Aaron types the exact phrase "show me the solution" after attempting.
  Then show a reference solution IN CHAT ONLY, explain it line by line, and ask him to retype
  it from memory. Never write it into files.
Outside `learning/**`, do the work fully: docs, tooling, CI, scripts, configuration.

## Environment
- Native Windows development. Repo: D:\Aaron\T3 Code\Scepter
  The path contains a space: ALWAYS quote paths in commands and scripts.
- Shell: PowerShell. Python 3.12 in .venv (.venv\Scripts\python.exe). Rust stable.
- Rust toolchain: GNU (`stable-x86_64-pc-windows-gnu`) for now, because the MSVC C++ workload
  is not installed (C: is nearly full). Switch to MSVC when it is; CI's windows runner uses MSVC.
  RUSTUP_HOME is D:\rust\rustup (a stale ~\.rustup also exists: ignore it).
- WSL2 Ubuntu only for Linux-only tasks (AddressSanitizer, perf), via
  `wsl.exe -d Ubuntu -- bash -lc "<command>"`. Never run the main build through WSL.
- Line endings: LF everywhere (.gitattributes). core.autocrlf is false.
- Global skills ponytail and graphify belong to Aaron: never modify or delete them.
  The ponytail plugin is disabled for this project in .claude/settings.json.
- Intel i3 12th gen: AVX2, FMA, AVX-VNNI, no AVX-512. 8 GB RAM. Intel integrated GPU.
- Rust edition 2024.

## Commands
- `python tasks.py setup`: create .venv and install dev tools
- `python tasks.py check`: format check, lint, all tests (run before every commit)
- `python tasks.py test`, `python tasks.py lint`, `python tasks.py fmt`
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
- learning/indent-lexer: INDENT/DEDENT lexer (Python)
- learning/calculator/python and learning/calculator/rust: lexer, parser, AST, evaluator
- learning/lox: pylox, Crafting Interpreters part 2 in Python; tests in learning/lox/tests
- learning/micrograd: autograd engine and tiny neural net
- tools/lox_test.py: Lox test runner
- docs/decisions.md, docs/learning-log.md, devlog/, PROGRESS.md
