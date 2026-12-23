# Phase 2, M1: the Rust front end

Code: [compiler/scepter-syntax](../../compiler/scepter-syntax/src). Files: `source.rs` (files and
spans), `diagnostics.rs` (the error type and the renderer), `tokens.rs`, `lexer.rs`, `ast.rs`,
`parser.rs`, `dump.rs` (debug printers), `pyrepr.rs` (Python-style text for strings and floats).
Tests: `compiler/scepter-syntax/tests/` and `tools/frontend_diff.py`.

## What it does

It turns a `.scep` file into tokens (`lex`) and then into an AST (`parse`), or into a list of
diagnostics with codes E01xx and E02xx. Nothing here knows about types.

`scepter check "<file>" --dump-tokens` and `--dump-ast` print both stages as text.

## How it works

1. **Spans count characters.** `Source` keeps the file as `Vec<char>`. A `Span` is a line, a column
   and two character offsets. This is not the fastest choice, but it makes the `^^^` underline land
   under the right letters for any input, and it is what Python does, so the two compilers print
   the same thing.
2. **The lexer** is the Phase 0 indent lexer plus the rules of the spec. It walks one line at a
   time. Blank and comment lines are skipped *before* the indentation is measured. A stack holds
   the widths of the open blocks: deeper means one INDENT, shallower means one DEDENT per block
   closed, and landing between two widths is E0102. A second stack holds the open brackets; while it
   is not empty there are no NEWLINE, INDENT or DEDENT tokens.
3. **The parser** is recursive descent: one method per rule, so `if_stmt`, `match_stmt`, `struct_def`
   look like the grammar. Binary operators use **Pratt parsing** (`binary(min_bp)`): every operator
   has a binding power, and the loop keeps taking operators that bind at least that tightly. The
   table of powers at the top of `parser.rs` *is* the precedence table of the spec.
4. **`not` and comparisons** need care. `not` sits between `and` and `==`, so `not a == b` means
   `not (a == b)`, but `a == not b` is an error. The Pratt code allows the prefix `not` only when
   `min_bp <= BP_NOT`. A comparison cannot chain; after one the parser checks the next token and
   reports E0205.
5. **`x |> f(y)` becomes `f(x, y)` inside the parser**, so nothing after it ever sees the pipe.
6. **Errors:** a failing rule returns `Err(Diagnostic)`. Statement and item loops catch it in
   `recover`, which records the error and calls `synchronize` (skip to the end of the line, and the
   indented block under it). The parser stops after 20 errors. Nesting deeper than 100 levels is
   E0210, so a hostile file cannot overflow the stack; the driver also runs the compiler on a
   256 MB stack thread.
7. **Expression ids.** Every `Expr` has a number unique in the file. The checker will keep the type
   of each expression in a table indexed by that number, so the tree stays read-only.

## How it is tested

- Unit tests ported from the prototype: `tests/lexer.rs` (31) and `tests/parser.rs` (49).
- **Snapshots (insta)** of the tokens and the AST of all 20 examples: `tests/snapshots/`.
- **Differential test:** `tools/frontend_diff.py` runs the Python prototype and `scepter` on every
  example *and on hundreds of randomly mutated programs* and requires identical stdout, stderr and
  exit code. The dumps are byte-identical on purpose, so the Python front end is the oracle.
- A seeded mutation test flips random bytes in real programs; the front end must never panic.

## Key ideas

- **A port is only trustworthy if you can compare it.** Printing the same text as the prototype made
  an automatic oracle for free.
- **Binding powers replace one function per precedence level**, and the table is data.
- **Error recovery is a design decision, not an afterthought:** skip to a known safe point, always
  make progress, and cap the output.

## Three things to try changing

1. Make `**` left-associative: change one number in `power()`; which test fails, and why?
2. Add the operator `%%` (say, "float modulo"): which files do you touch in the lexer, the token
   table and the parser? What does `frontend_diff.py` say until the prototype is changed too?
3. Lower `MAX_ERRORS` to 3 and run `scepter check` on a file with many mistakes. Is the last error
   you see still useful?
