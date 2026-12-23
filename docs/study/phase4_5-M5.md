# Study note P45-M5: how `scepter fmt` works

Code: [fmt.rs](../../compiler/scepter-syntax/src/fmt.rs) (the layout) and
[format.rs](../../compiler/scepter-driver/src/format.rs) (files, `--check`, stdin).
Rules: docs/syntax-spec-v0.md, "Formatting".

## The idea: move the spaces, touch nothing else

A formatter could print the syntax tree back as text. The tree has already forgotten the comments, your
parentheses and whether you wrote `0xFF` or `255`, so all of that would have to be brought back. This one
works on the **tokens** instead. Between two tokens there can only be white space and comments, so the
job is to choose the white space again.

That also gives a cheap proof. At the end the result is read again and its tokens are compared with those
of the input. If anything but white space and the comma that closes a list differs, there is an error and
the file is not written.

## Step by step

1. **Read the file** with the compiler's own lexer and parser. A file with an error is refused.
2. **Collect the comments** from the gaps between tokens (`gap`).
3. **One logical line becomes a document** (`Builder`): text, plus places where it *may* break. Those
   exist only inside brackets, because only there does a new line mean nothing.
4. **Print the document** (`Printer`). A bracket whose content fits stays on one line. If not, its content
   gets a line of its own. If that is still too long, every item does.
5. **Indentation and blank lines** (`layout`, `blank_lines`) go around the finished lines.

The heart is `fits`: does this group fit on the rest of the line, up to the next place that can break?
That one question decides that `f(short).g(long)` breaks inside `g` and not inside `f`.

## What the tests found

The unit tests check one rule each. Three bugs were found by looking wider:

- **Two spaces after every comma**, seen by reading the output. The token check cannot see that: spaces
  are what it ignores. A safety check only covers what it compares.
- **A comment after a comma moved to the next line**, found by a test with comments in odd places.
- **Formatting twice gave another result than once**, found by scrambling: take a formatted program,
  change its white space at random, add comments, and format again.

## Three things to try

1. Set `WIDTH` to 60, run `cargo test -p scepter-syntax --test fmt`, and see which tests notice.
2. Make `**` hug its operands (`x**2`) when both sides are simple. It is one more case in `spaces`.
3. Remove the `beside` handling of commas in `spaces` and watch which test fails, and how.
