# Indent lexer

**Goal:** turn Python-style indentation into explicit `INDENT` and `DEDENT` tokens, the way
Scepter's real lexer will. A parser can then treat a block like `{ ... }` in C.

- **Study guide:** Module 2.2 (lexing).
- **You write:** `lex()` in `indent_lexer.py`. Its docstring and `test_indent_lexer.py` are the spec.
- **Run the tests:** `.venv\Scripts\python.exe -m pytest learning/indent-lexer`

**Done when:** every test passes, with none skipped.
