# pylox

**Goal:** build the jlox tree-walking interpreter from *Crafting Interpreters* part 2
(chapters 4 to 13), translating the book's Java into Python as you go.

- **Study guide:** Module 2. **Book:** craftinginterpreters.com, chapters 4 to 13.
- **You write:** everything in `pylox/`. Only `__main__.py` exists, and its docstring gives the
  exit-code rules the test runner relies on.
- **Chapters 4 to 7** (scanner, AST, parser, evaluating expressions) have no automated tests.
  Check them in your REPL (`python -m pylox`, from this folder), then ask for `/review-code`.
- **Chapters 8 to 13:** `python tasks.py lox --upto 8` (or 9, 10 ...), from the repo root.
  Add `--only 10` for one chapter and `-v` to see expected vs actual output.

## How the tests work

Each file in `tests/chNN_*/` is a Lox program. Comments in it say what must happen:

| Comment | Meaning |
| --- | --- |
| `// expect: 3` | the next line printed to stdout is `3` |
| `// expect runtime error: Undefined variable 'x'.` | stderr has that line, exit code 70 |
| `// [line 2] Error at ';': Expect expression.` | stderr has that line, exit code 65 |

These tests were written for this repo. The book's own repository
(github.com/munificent/craftinginterpreters, folder `test/`) has the full official suite,
which you can try later.

**Done when:** `python tasks.py lox --upto 13` passes every file.
