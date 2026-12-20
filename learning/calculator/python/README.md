# Calculator (Python)

**Goal:** the whole front end of a language, in miniature: a lexer (text to tokens), a
recursive-descent parser (tokens to AST), and a tree-walking evaluator. Variables, `%` and `**` included.

- **Study guide:** Module 2.9.
- **You write:** `tokenize`, `parse`, `evaluate` and `run` in `calculator.py`. The AST classes
  and errors are given. The precedence table at the top of the file is the grammar.
- **Run the tests:** `.venv\Scripts\python.exe -m pytest learning/calculator/python`

**Done when:** every test passes, with none skipped. Then do the Rust version (`../rust`).

**Status:** a reference solution is in place and every test passes (written in autonomous mode, see CLAUDE.md). Read `STUDY.md` for how it works and 3 changes to try. To practise from scratch, replace the function bodies with `TODO(human)` stubs in a scratch copy and use the tests as the spec.
