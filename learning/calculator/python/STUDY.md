# Python calculator: study notes

Study guide: Module 2.9. Code: [calculator.py](calculator.py). Tests: `test_calculator.py`.

## The pipeline

```
"2 + 3 * 4"  --tokenize-->  [NUM 2, OP +, NUM 3, OP *, NUM 4, EOF]
             --parse------>  Binary("+", Num(2), Binary("*", Num(3), Num(4)))
             --evaluate--->  14.0
```

This is the shape of every compiler front end and interpreter. Scepter's prototype will have the
same three stages, with a lot more grammar.

## How it works, step by step

**1. `tokenize`** walks the text with an index `i`:
- space → skip; digit → read digits (and a `.` only if a digit follows); letter or `_` → read a
  name; `**` is checked *before* `*`; one-character operators come from a small string;
  anything else → `LexError`. The list always ends with one `EOF` token.

**2. `parse`** is *recursive descent*: one method per grammar rule, each calling the rule of the
next higher precedence.

```
statement  = NAME "=" expression | expression
expression = term   (("+" | "-") term)*          lowest precedence
term       = unary  (("*" | "/" | "%") unary)*
unary      = "-" unary | power
power      = atom ["**" unary]                   highest precedence
atom       = NUM | NAME | "(" expression ")"
```

- `(...)*` is a **loop**. Building `Binary(op, node, next)` each time puts the old tree on the
  *left*, so `10 - 4 - 3` becomes `(10 - 4) - 3`: **left-associative**.
- `power` calls `unary` for its right side. `2 ** 3 ** 2` therefore parses the right `3 ** 2` first:
  **right-associative**. It also lets the exponent start with `-` (`2 ** -1`).
- `-2 ** 2`: `unary` sees `-`, then calls `unary` → `power` → `2 ** 2`. The result is
  `-(2 ** 2) = -4`, as in Python.
- `statement` peeks two tokens ahead to tell `x = 1` from the expression `x`.
- Leftover tokens (`2 3`) are caught at the end of `statement`; a missing `)` in `atom`.

**3. `evaluate`** walks the tree bottom-up: a node's value needs its children's values first.
`Assign` stores into the `env` dict. Python's `ZeroDivisionError`, `OverflowError` and complex
results are turned into `CalcError`s.

## Key ideas

- **Precedence lives in the shape of the tree**, not in any number. The `*` node sits *below* the
  `+` node, so it is computed first. Compare the tests `test_multiplication_is_a_child_of_addition`.
- **Grammar rule = function.** Higher precedence = called later = deeper in the call chain.
- **Loop vs recursion decides associativity:** a loop that grows the left side is left-assoc;
  recursing on the right side is right-assoc.
- **Each stage has its own error type** (`LexError`, `ParseError`, `NameError_`), so a caller can
  tell *where* the problem was.

## Three changes to try yourself

1. **Floor division `//`.** Add a token, put it in the `term` rule next to `*`, and give it a
   `Binary` case in `evaluate`. (Careful with the tokenizer: `/` vs `//`, like `*` vs `**`.)
2. **Function calls.** Add `sqrt(16)` and `abs(-3)`. New grammar: `atom = NAME "(" expression ")"`.
   You need a new AST node (`Call`) and a table of functions in `evaluate`.
3. **Comparisons.** Add `<`, `>`, `==` below `+ -` in precedence (so `1 + 1 == 2` works). Make
   them return `1.0` or `0.0`. Where does the new grammar rule go, and what does it call?

Run: `.venv\Scripts\python.exe -m pytest learning/calculator/python`
