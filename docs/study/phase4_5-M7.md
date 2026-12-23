# Study note P45-M7: questions about a program that does not exist yet

Code: [complete.rs](../../compiler/scepter-lsp/src/complete.rs),
[edits.rs](../../compiler/scepter-lsp/src/edits.rs),
[cursor.rs](../../compiler/scepter-lsp/src/cursor.rs). Reference: [docs/lsp.md](../lsp.md).

## The problem

You type `print(p.` and want to see the fields of `p`. At that moment the line is broken: a bracket is open
and nothing follows the dot. The parser throws the line away, and with it the only mention of `p.`.

## The idea: ask about a repaired copy

The server makes a copy of the program in which that one statement is replaced by something that parses:

```python
    print(p.                 # what you typed
    p.__missing_name         # what the checker sees in the copy
```

The checker complains that `Point` has no field `__missing_name`. Nobody reads that. On the way it had to
find out the type of `p`, and that is what we came for.

## Step by step: completion

1. `Cursor::new` walks through the characters: in a string? which brackets are open? is there a dot?
2. No dot: every variable whose block reaches the cursor, then the file's own names, imports, built-ins and
   keywords, in that order.
3. A dot: look for the type in the program as it is, then in one copy, then in another.
4. The type gives the members: fields and methods, variants, or the contents of a module.

## Key ideas

- **Rename is an experiment, not a rule book.** There are many ways to clash: another variable, a parameter
  in an inner block, a function that is called there, a field with that name. Instead of listing them, the
  edits are applied to a copy. Then two questions: does the compiler find anything new? Are there exactly as
  many uses as before? The second one catches two variables quietly becoming one.
- **Characters when there is no tree.** `cursor.rs` knows nothing about Scepter's grammar beyond strings,
  comments and brackets. That little is still true in the middle of a word.
- **A property says more than an example.** "Completion offers every name that is used" is one sentence, and
  it tests 9,769 places that nobody had to write down.

## What the properties found

The hand-written tests passed, and then:

- `std.` offered nothing after `import std.fs`;
- behind `case` there were ordinary names, not the variants;
- `from std import ...` was not known, because `std` has no file. A sample of every third place had missed
  this one, all of them found it.

## Three things to try

1. In `rename`, remove the comparison of `now` with `places.len()` and run `tests/editing.rs`. One test
   fails: why does the compiler not notice that one, while it catches all the others?
2. Add a quick fix for E0414 (missing fields when a struct is built). `building` in `complete.rs` already
   knows the fields.
3. Make completion insert `f(` instead of `f`, try it in an editor for a day (after M8), and decide whether
   you like it.
