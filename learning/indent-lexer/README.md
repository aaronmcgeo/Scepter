# Indent lexer

**Goal:** turn Python-style indentation into explicit `INDENT` and `DEDENT` tokens, the way
Scepter's real lexer will. A parser can then treat a block like `{ ... }` in C.

- **Study guide:** Module 2.2 (lexing).
- **You write:** `lex()` in `indent_lexer.py`. Its docstring and `test_indent_lexer.py` are the spec.
- **Run the tests:** `.venv\Scripts\python.exe -m pytest learning/indent-lexer`

**Done when:** every test passes, with none skipped.

**Status:** a reference solution is in place and every test passes (written in autonomous mode, see CLAUDE.md). Read `STUDY.md` for how it works and 3 changes to try. To practise from scratch, replace the function bodies with `TODO(human)` stubs in a scratch copy and use the tests as the spec.
