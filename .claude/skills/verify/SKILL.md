---
name: verify
description: Run all formatting checks, linters and tests, and explain the results plainly. Use before every commit, after finishing an exercise, or when Aaron asks "does it pass" or "run the tests".
---

# Verify

1. Run `python tasks.py check`. If .venv is missing, run `python tasks.py setup` first.
2. Summarize in a short table: format, lint, Python tests (passed, skipped, failed), Rust tests.
3. If anything fails, explain the FIRST failure in plain words: what the test expected, what
   happened, and which line. Don't fix code in learning/. Offer /hint instead.
4. If formatting is the only problem, run `python tasks.py fmt` (this is allowed everywhere), then re-run.
5. Update the exercise status table in PROGRESS.md (tests passing, date).
