# Scepter syntax spec v0

DRAFT. Updated with `/spec` after each decision. Nothing here is decided until it appears in
`docs/decisions.md`.

## Grammar (EBNF)

_Empty until Batch A and B are decided._

## Keywords

Decided (DQ-06, 2026-12-21, autonomous default).

**Active keywords:**

```
def return if elif else while for in break continue pass
and or not match case struct enum model par comptime
True False None
```

**Reserved for future use.** These cannot be used as names (error E0208):

```
import from as impl trait const mut var let class try except raise
with yield async await global lambda del is assert fn type unsafe
```

Not keywords, just ordinary names with a meaning: `self` (first parameter of a method), `_` (the
wildcard pattern), the built-in functions (`print`, `len`, `range`, `str`, `abs`, `min`, `max`,
`sqrt`, `grad`, and the type conversions such as `i64`), and the built-in constructors `Some`,
`Nothing`, `Ok` and `Err`.

## Operator precedence

## Comments

Decided: `#` line comments only (DQ-02, 2026-12-21).

- A `#` outside a string starts a comment that runs to the end of the line.
- A comment may fill a whole line or follow code on the same line.
- A whole-line comment never changes the indentation level (see Indentation rules).
- There are no block comments, doc comments or docstrings in v0. `##` is an ordinary comment.
  Doc comments are deferred to Phase 2 or later.

```
# total price after tax
price = base * 1.2   # 20% tax
```

## Number literals

Decided (DQ-03, 2026-12-21):

- Decimal integers: `42`, `1_000_000`. Underscores group digits and have no other meaning.
- Hex `0xFF`, binary `0b1010`, octal `0o17`.
- Floats: `3.14`, `1e-3`, `2.5e10`.
- An integer literal without a suffix has type `i64`; a float literal without a suffix has `f64`.
- A **type suffix** fixes the type: `10u8`, `255u8`, `5i64`, `1.0f32`, `1e-3f64`.
  The valid suffixes are the primitive numeric types (DQ-14 will confirm the list).
- A suffix on the wrong kind of number (for example `1.5u8`) is an error.
- Hex, binary and octal literals take integer suffixes only (`0xFFu8`). `f32` can't follow a hex
  literal, because `f` is a hex digit.

```
count = 1_000_000
mask = 0xFFu8
rate = 1e-3f32
```

## Line continuation

Decided (DQ-05, 2026-12-21; autonomous-mode default):

- A statement ends at the end of its line, except inside `( )`, `[ ]` or `{ }`.
- Inside brackets, newlines and indentation are ignored, and comments are allowed.
- There is no backslash continuation. To break a long expression outside brackets, wrap it in
  parentheses.

```
total = compute(
    a,
    b,       # a comment is fine here
)
```

Lexer note: this needs a bracket-depth counter. While the depth is above 0, no `NEWLINE`,
`INDENT` or `DEDENT` tokens are produced.

## String literals

Decided (DQ-04, 2026-12-21):

- A string is written between double quotes: `"hello"`. Single quotes are not string delimiters.
- Escapes: `\n` newline, `\t` tab, `\\` backslash, `\"` quote, `\0` null. Any other escape is an error.
- A raw string has an `r` before the opening quote: `r"C:\data\x.bin"`. Backslashes are kept as
  they are, so no escapes are processed.
- A string must end on the same line it starts. An unterminated string is an error.
- A `#` inside a string is part of the text, not a comment.
- No f-strings or interpolation in v0. `f"..."` is not a string prefix yet. Build text with `+`.

```
msg = "loss: " + str(loss)
path = r"C:\data\x.bin"
tag = "item #3"      # the # in the string is text; this one starts a comment
```

## Indentation rules

Decided: spaces only, any consistent width (DQ-01, 2026-12-20).

- Indentation is counted in **spaces**. A tab in the indentation of a line is a lexer error.
- The width of one level is **not fixed**: a block may use 2, 3, 4 or any number of spaces more
  than its parent, as long as every line of the block uses the same width.
- A line that is **more indented** than the current block opens a block (one `INDENT`).
- A line that is **less indented** closes blocks: one `DEDENT` per closed block. The new width
  must equal the width of a block that is still open, otherwise it is an error.
- At the end of the file every open block is closed.
- Blank lines, whitespace-only lines and whole-line comments never change the indentation level.

```
if a:
  if b:        # 2 spaces: fine
    run()      # 4 spaces total: fine
```

Edge case: dedenting to a width no open block used is an error.

```
if a:
        x      # 8 spaces
    y          # 4 spaces: error, no open block has width 4
```

## Appendix: Errors

Code ranges: E01xx lexer, E02xx parser, E03xx names and scope, E04xx types, E05xx runtime.

| Code | Title | Description |
| --- | --- | --- |
| TBD (E01xx) | tab in indentation | A tab character appears in a line's indentation. Code and wording to be chosen by Aaron. |
| TBD (E01xx) | unterminated string | A string has no closing quote before the end of the line. Code and wording to be chosen by Aaron. |
| TBD (E01xx) | unknown escape | A backslash is followed by a character that is not a valid escape. Code and wording to be chosen by Aaron. |
| TBD (E01xx) | invalid number literal suffix | A suffix does not fit the number, for example `1.5u8`. Code and wording to be chosen by Aaron. |
| TBD (E01xx) | inconsistent dedent | A line dedents to a width that no open block uses. Code and wording to be chosen by Aaron. |
