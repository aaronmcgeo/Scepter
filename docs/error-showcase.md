# Error showcase

Every Scepter error has a **code**, a **file:line:column**, the **source line** with the exact
characters underlined, a **label** saying what was expected and what was found, and a **help**
line when there is a concrete fix. The three below are real output of the prototype, pinned by
tests in `prototype/tests/test_diagnostics.py`. The full list of codes is in
`docs/syntax-spec-v0.md`, appendix "Errors".

## 1. A mismatched type, with the fix

`examples/16_error_types.scep`

```
error[E0401]: mismatched types
 --> examples/16_error_types.scep:8:21
  |
8 |     total = "ten" + count
  |                     ^^^^^ expected str, found i64
  |
  = help: turn the value into text with `str(x)`
```

Why it is good: the underline is on the operand that is wrong (not the whole line), the label says
both types, and the help gives the actual way out. The checker types both sides, takes the left
side as the type the right side must have, and a small table (`conversion_help`) picks the help.

## 2. A misspelled name, with "did you mean"

`examples/17_error_names.scep`

```
error[E0301]: cannot find `totl`
 --> examples/17_error_names.scep:8:11
  |
8 |     print(totl)
  |           ^^^^ not defined in this scope
  |
  = help: did you mean `total`?
```

Why it is good: a typo gets one confident suggestion, never a list. `suggest()` asks Python's
`difflib` for the single closest visible name above a similarity cut-off of 0.7; when nothing is
close, there is no help line at all rather than a wrong guess.

## 3. A `match` that forgets a case

`examples/18_error_match.scep`

```
error[E0405]: non-exhaustive match
  --> examples/18_error_match.scep:13:11
   |
13 |     match c:
   |           ^ missing: Blue
   |
   = help: add `case Blue:`, or a `case _:`
```

Why it is good: it names the missing variant and shows the line to add. For a variant with values
the help shows the shape, such as `case Rect(_, _):`. The same mistake is reported only once: the
function is not also blamed for "missing return".

## More messages worth knowing

| Situation | Code | What you see |
| --- | --- | --- |
| a typo in a field or method | E0404 | `did you mean \`norm2\`?` |
| `7 / 2` on integers | E0407 | help: use `//` for integer division, or convert with `f64(x)` |
| `x = []` with no type | E0406 | help: give the variable a type, for example `xs: list[i64] = []` |
| a missing block after `:` | E0202 | label: the block after this `:` is empty or not indented |
| `a < b < c` | E0205 | help: use `and`, for example `a < b and b < c` |
| a reserved word as a name | E0108 | label: reserved for a future version of Scepter |
| list index out of range | E0502 | label: the index is 5, but the list has 3 items |

## Inspiration (design lessons, in my own words)

Lessons taken from how Rust's and Elm's compilers write errors, kept as rules for Scepter:

1. **Point at the exact place**, with a short underline, not at the whole line.
2. **Say what was expected and what was found**, in the label, in that order.
3. **Offer one fix**, and only when it is likely right. A wrong suggestion is worse than none.
4. **Use plain words** and the same names the user wrote; no internal jargon.
5. **Report all the errors you can in one run**, but never a chain caused by one mistake: after the
   first error in an expression, its type is `ERROR` and nothing more is said about it.
