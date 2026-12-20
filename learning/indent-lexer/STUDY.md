# Indent lexer: study notes

Study guide: Module 2.2. Code: [indent_lexer.py](indent_lexer.py). Tests: `test_indent_lexer.py`.

## The problem

C marks blocks with `{` and `}`. Python and Scepter mark them with **indentation**. A parser can't
count spaces, so the lexer turns indentation into tokens: `INDENT` acts like `{`, `DEDENT` like `}`.

```
if x:          LINE "if x:"  NEWLINE
    y          INDENT  LINE "y"  NEWLINE
z              DEDENT  LINE "z"  NEWLINE
               EOF
```

## How `lex()` works, step by step

1. **The stack.** `open_widths = [0]` holds the width of every open block. `0` is the top level.
2. **Loop over lines**, numbered from 1 (`enumerate(lines, start=1)`).
3. **Skip** blank lines, whitespace-only lines and `#` comment lines *before* measuring anything.
   If you measured first, an 8-space comment inside a 4-space block would open a block.
4. **Measure** the indentation: the spaces (and tabs) before the first real character. A tab is an
   `IndentError` (Scepter allows spaces only).
5. **Compare** the width with the top of the stack:
   - **deeper** → push the width, emit one `INDENT` (however many spaces deeper it is);
   - **equal** → nothing happens;
   - **shallower** → `while width < top`: pop, emit one `DEDENT`. Several blocks can close at once.
6. **Validate.** After popping, the width must equal the new top. Stack `[0, 8]`, line at 4: pop
   the 8, now the top is 0, and `4 != 0` → no open block has width 4 → `IndentError`.
7. **Emit** `LINE` (stripped text) and `NEWLINE`.
8. **End of file:** pop everything except the `0`, one `DEDENT` each, then `EOF`. These get the
   line number *after* the last line.

## Key ideas

- **A stack is memory with a "most recent first" rule.** Blocks nest, so the innermost open
  block is always the one that closes first. That is exactly a stack.
- **The stack is also the validity check.** An indentation is legal only if it equals a width
  that is still on the stack.
- **`while`, not `if`, for dedents.** The number of blocks to close isn't known in advance.
- **Skip first, measure second** (step 3 above): order of checks changes behaviour.
- CPython's tokenizer uses the same algorithm. Scepter's real lexer will too (Phase 1, M1).

## Three changes to try yourself

1. **Fixed width.** Make every indent exactly 4 spaces (design question DQ-01 option B): raise an
   `IndentError` if a line is deeper by anything other than 4, or its width isn't a multiple of 4.
   Which existing tests break, and why? (Hint: look at the dedent test, which jumps 0 → 8.) Fix
   or rewrite those tests, then add 2 new ones for the new error.
2. **Trailing comments.** Make `x = 1  # note` give `LINE "x = 1"` (drop the comment). Careful: a
   `#` inside a string must stay. Start by ignoring strings, then think about what you'd need.
3. **Collect all errors.** Instead of raising on the first bad line, gather every `IndentError`
   and raise once with the list. Your parser will need this for good error messages later.

Run after each change: `.venv\Scripts\python.exe -m pytest learning/indent-lexer`
