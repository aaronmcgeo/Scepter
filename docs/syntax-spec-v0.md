# Scepter syntax spec v0

**Version: v0.2 (Phase 3, 2026-12-22).** v0 was frozen 2026-12-21 (end of Phase 1); the section
"v0.2 additions" lists everything added since, each with its decision (DQ-31 to DQ-40). Changes after this date go in a new version
(v0.1, v1) with a decision in `docs/decisions.md`. Every rule here was decided in
`docs/decisions.md` (DQ-01 to DQ-30) and is implemented by the Python prototype in `prototype/`;
the programs in `examples/` are its tests. See "Known gaps" at the end for what v0 leaves out.

## Grammar (EBNF)

The complete v0 grammar. `NAME`, `INT`, `FLOAT`, `STRING`, `NEWLINE`, `INDENT`, `DEDENT` and
`EOF` are tokens from the lexer (see Number literals, String literals and Indentation rules).
Quoted words and symbols are tokens of their own. `[ x ]` is optional, `{ x }` is zero or more.
Rule names are snake_case.

```
program      = { item | statement } EOF ;          (* statements at the top level: v0.6, only in the main file *)
item         = function | struct_def | enum_def | constant ;
constant     = NAME ":" type "=" expr NEWLINE ;

function     = "def" NAME "(" [ params ] ")" [ "->" type ] ":" block ;
params       = param { "," param } [ "," ] ;
param        = NAME ":" type | "self" ;

struct_def   = ( "struct" | "model" ) NAME ":" NEWLINE INDENT member { member } DEDENT ;
member       = field | function | "pass" NEWLINE ;
field        = NAME ":" type [ "=" expr ] NEWLINE ;

enum_def     = "enum" NAME ":" NEWLINE INDENT variant { variant } DEDENT ;
variant      = NAME [ "(" type { "," type } ")" ] NEWLINE ;

block        = NEWLINE INDENT statement { statement } DEDENT ;
statement    = simple NEWLINE | if_stmt | while_stmt | for_stmt | match_stmt | comptime_stmt ;
simple       = "pass" | "break" | "continue" | "return" [ expr ] | assignment | expr ;
assignment   = expr [ ":" type ] "=" expr | expr aug_op expr ;
aug_op       = "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" ;

if_stmt      = "if" expr ":" block { "elif" expr ":" block } [ "else" ":" block ] ;
while_stmt   = "while" expr ":" block ;
for_stmt     = [ "par" ] "for" NAME "in" expr ":" block ;
comptime_stmt = "comptime" ":" block ;
match_stmt   = "match" expr ":" NEWLINE INDENT case { case } DEDENT ;
case         = "case" pattern ":" block ;
pattern      = "_" | NAME | literal | variant_pat ;
variant_pat  = [ NAME "." ] NAME "(" [ bind { "," bind } ] ")" ;
bind         = NAME | "_" ;
literal      = [ "-" ] INT | STRING | "True" | "False" ;

type         = NAME [ "[" type_arg { "," type_arg } "]" ] | "None" ;
type_arg     = type | INT ;

expr         = pipe ;
pipe         = ternary { "|>" ternary } ;
ternary      = or_expr [ "if" or_expr "else" ternary ] ;
or_expr      = and_expr { "or" and_expr } ;
and_expr     = not_expr { "and" not_expr } ;
not_expr     = "not" not_expr | comparison ;
comparison   = bit_or [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" ) bit_or ] ;
bit_or       = bit_xor { "|" bit_xor } ;
bit_xor      = bit_and { "^" bit_and } ;
bit_and      = shift { "&" shift } ;
shift        = sum { ( "<<" | ">>" ) sum } ;
sum          = term { ( "+" | "-" ) term } ;
term         = unary { ( "*" | "/" | "//" | "%" | "@" ) unary } ;
unary        = ( "-" | "~" ) unary | power ;
power        = postfix [ "**" unary ] ;
postfix      = atom { call | index | field_access } ;
call         = "(" [ arg { "," arg } [ "," ] ] ")" ;
arg          = [ NAME "=" ] expr ;
index        = "[" expr "]" ;
field_access = "." NAME ;
atom         = INT | FLOAT | STRING | "True" | "False" | "None" | NAME
             | "(" expr ")" | list ;
list         = "[" [ expr { "," expr } [ "," ] ] "]" ;
```

Notes:
- The target of an assignment is parsed as an expression and must turn out to be a name, an index
  (`xs[i]`) or a field (`p.x`); anything else is error E0204.
- A lone `NAME` in a `case` is a variant pattern if it names a variant of the matched enum (or
  `Nothing`), and otherwise binds the whole value. A literal pattern or `_` never binds.
- In `variant_pat` the short form `Variant(a, b)` and the qualified form `Name.Variant(a, b)` mean
  the same. A payload-less variant is written without parentheses (`Nothing`, `Circle`).
- `x |> f` means `f(x)`, and `x |> f(y)` means `f(x, y)`: the left value becomes the first argument.
- A comparison cannot be chained: `a < b < c` is error E0205.

## Keywords

Decided (DQ-06, 2026-12-21, autonomous default).

**Active keywords:**

```
def return if elif else while for in break continue pass
and or not match case struct enum model par comptime
True False None
```

**Reserved for future use.** These cannot be used as names (error E0108):

```
impl trait const mut var let class raise
yield async await global lambda del is assert fn type unsafe
```

Later versions made keywords of `import`, `from` (v0.2), `with` (v0.3) and `as` (v0.6, only in imports from Python). After a `.` and in front of the `=` of an
argument every word is a name (v0.6): `re.match(x)`, `f(type=1)`.

Not keywords, just ordinary names with a meaning: `self` (first parameter of a method), `_` (the
wildcard pattern), the built-in functions (`print`, `len`, `range`, `str`, `abs`, `min`, `max`,
`sqrt`, `grad`, and the type conversions such as `i64`), and the built-in constructors `Some`,
`Nothing`, `Ok` and `Err`.

## Operator precedence

From the tightest binding (top) to the loosest (bottom).

| Level | Operators | Associativity |
| --- | --- | --- |
| 1 | call `f(x)`, index `xs[i]`, field `p.x` | left |
| 2 | `**` | right; binds tighter than a unary minus on its left, so `-2 ** 2` is `-4`; its right side may start with `-` |
| 3 | unary `-` `~` | right |
| 4 | `*` `/` `//` `%` `@` | left |
| 5 | `+` `-` | left |
| 6 | `<<` `>>` | left |
| 7 | `&` | left |
| 8 | `^` | left |
| 9 | `\|` | left |
| 10 | `==` `!=` `<` `<=` `>` `>=` | none: cannot be chained |
| 11 | `not` | right |
| 12 | `and` | left |
| 13 | `or` | left |
| 14 | `a if c else b` | right |
| 15 | `\|>` | left |

Assignments (`=`, `+=`, ...) are statements, not expressions, so they have no level.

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

## Program structure

Decided: DQ-30 and DQ-29 (2026-12-21, autonomous defaults). DQ-75 replaces DQ-30 in v0.6: see "Programs without `main`" there.

A program is one file. At the top level only these may appear: functions (`def`), structs
(`struct`, `model`), enums (`enum`) and constants (`NAME: T = expr`). Anything else (an
expression, a loop, an assignment) at the top level is error E0208.

Execution starts at `def main():`. `main` has no parameters and returns None. A program without
`main` is error E0304. Definitions can appear in any order and see each other. A constant is
evaluated before `main` runs, in file order, and cannot be reassigned (E0413).

Modules and `import` are deferred to Phase 2 (DQ-29).

```
LIMIT: i64 = 100

def main():
    print(LIMIT)
```

## Types

Decided: DQ-14, DQ-15, DQ-19, DQ-20, DQ-21, DQ-26.

| Type | Meaning |
| --- | --- |
| `i8 i16 i32 i64`, `u8 u16 u32 u64` | signed and unsigned integers; `int` is another name for `i64` |
| `f32`, `f64` | floats; `float` is another name for `f64` |
| `bool` | `True` or `False` |
| `str` | text (immutable) |
| `None` | the type of "no value"; the type of a function that returns nothing |
| `list[T]` | a growable list of `T` |
| `Option[T]` | `Some(x)` or `Nothing` |
| `Result[T, E]` | `Ok(x)` or `Err(e)` |
| `Tensor[dtype, d1, d2, ...]` | a tensor annotation (syntax only in v0) |
| a struct or enum name | a user-defined type |

Integer arithmetic that leaves the range of its type is a runtime error (E0503), not a wrap-around.
Structs, enums and lists are **reference types**: `b = a` makes both names refer to the same
object, as in Python. Numbers, `bool` and `str` are values.

A user-defined generic type or function (`def f[T](...)`) is not supported in v0 (DQ-21).

```
count: i32 = 3
ratio: float = 0.5               # `float` means f64
names: list[str] = ["a", "b"]
maybe: Option[i64] = Nothing
outcome: Result[i64, str] = Ok(1)
```

## Numeric rules

Decided: DQ-22, DQ-23, DQ-24.

- There are **no implicit conversions**. `i32 + i64`, `i64 + f64` and `f32 + f64` are errors (E0401).
  Convert explicitly with the type name used like a function: `f64(n)`, `i32(x)`, `u8(300)`.
- A conversion from float to integer truncates toward zero. A value that does not fit the target
  type is a runtime error (E0503).
- An **unsuffixed literal takes the expected type**. In `x: u8 = 200`, `f(3)` where the parameter is
  `f64`, or `y + 1` where `y` is `i32`, the literal becomes that type. An integer literal may
  become a float type (`z: f64 = 1`), but a float literal never becomes an integer type. A literal
  that does not fit its type is E0410. With nothing to go on, an integer literal is `i64` and a float
  literal is `f64`. A suffixed literal (`10u8`) has exactly that type.
- `/` works on floats only. `//` (floor division, like Python) and `%` (sign follows the divisor, like
  Python) work on integers and floats. `**` works on two numbers of the same type; an integer
  raised to a negative exponent is a runtime error (E0505).
- `&`, `|`, `^`, `~`, `<<`, `>>` work on integers of one type. `@` is for tensors only (E0407 otherwise).
- Comparisons need two operands of the same type. `==` and `!=` work on numbers, `bool` and `str`;
  `<`, `<=`, `>`, `>=` on numbers and `str`.
- Conditions of `if`, `elif`, `while`, the ternary, and the operands of `and`, `or`, `not` must be
  `bool` (E0408). There are no truthy values.

```
x: f64 = 1            # the literal 1 becomes 1.0
n: i32 = 7
half = f64(n) / 2.0   # explicit conversion, then float division
big = n * 1000000000  # runtime error E0503 if it does not fit in i32
```

## Variables and scope

Decided: DQ-08, DQ-09, DQ-15.

- `x = e` creates a variable if `x` is not visible in an enclosing block of the same function.
  Otherwise it **reassigns** the existing variable, and `e` must have the same type (E0401).
- `x: T = e` also declares `x`, with an explicit type. Using `x: T = e` for a name that is already
  visible is error E0302.
- A variable is visible from its first assignment to the end of the block that contains it.
  A `for` variable is visible in the loop body only. There is no shadowing: a name in an inner
  block always refers to the outer variable if one exists.
- Everything is mutable. Module constants are not: assigning to one is E0413.
- Type inference is for local variables only. Parameters and return types are always written.

```
def total(xs: list[i64]) -> i64:
    sum = 0                # declares sum: i64
    for x in xs:           # x lives in the loop body
        sum += x
    return sum
```

## Functions

Decided: DQ-07, DQ-15.

`def name(a: T, b: U) -> R:` followed by an indented block. A missing `-> R` means `-> None`.
A function whose return type is not `None` must return a value on every path (E0411). `return`
without a value is allowed in a `None` function. Recursion is allowed. Arguments are matched by
position and by type: a wrong count is E0402.

A function name is a value only in two places: as the argument of `grad(f)`, and as the right side
of the pipe `x |> f`.

```
def area(w: f64, h: f64) -> f64:
    return w * h

def log(message: str):            # no `->`: returns None
    print("log:", message)
```

## Statements

Decided: DQ-12, DQ-13, DQ-28.

- `pass`, `break`, `continue` (the last two only inside a loop, otherwise E0305), `return`.
- `if c:` / `elif c:` / `else:` with blocks. Each block opens its own scope.
- `while c:`.
- `for x in range(n):`, `for x in range(a, b):`, `for x in range(a, b, step):` (integers; the
  variable has the type of the bounds) and `for x in xs:` over a `list[T]`.
  `range` can only be used here. `step` may be negative but not zero (E0505).
- `par for` is parsed like `for` and runs sequentially in v0.
- `comptime:` followed by a block runs like an ordinary block in v0.
- A call may be used as a statement; its value is dropped.

```
total = 0
for i in range(1, 6):
    if i % 2 == 0:
        continue
    total += i                    # 1 + 3 + 5
while total > 5:
    total -= 4
```

## Expressions

Decided: DQ-10, DQ-11, DQ-13.

- Literals, names, `( e )`, list literals `[a, b]`, calls, indexing `xs[i]`, field access `p.x`.
- Operators by level are in the precedence table above.
- Ternary: `a if c else b`; both branches have the same type, and the condition is a `bool`.
- Pipe: `x |> f` is `f(x)`; `x |> f(y)` is `f(x, y)`. It works with functions, methods are not
  piped.
- `and` and `or` short-circuit.
- Strings concatenate with `+` and compare with `==` and `<`. Use `str(x)` to turn a value into text.

```
total = 4
big = 3 if total > 2 else 0            # ternary
text = "n=" + str(total)               # strings join with +
root = 2.0 |> sqrt                     # pipe: sqrt(2.0)
fine = total >= 0 and not (total == 9) # and, or, not
```

## Structs and methods

Decided: DQ-16, DQ-17, DQ-27 (`model`).

```
struct Particle:
    x: f64
    v: f64 = 0.0                      # a default value

    def step(self, dt: f64):          # a method: `self` first, no annotation
        self.x += self.v * dt

p = Particle(1.0)                     # fields in order; defaults fill the rest
q = Particle(x=2.0, v=1.0)            # or by keyword (struct construction only)
p.step(0.5)
```

- Construction takes the fields in order or by keyword. Missing fields need defaults (E0414),
  unknown names are E0404, too many are E0402.
- Field and method lookup that fails is E0404. A field is read with `p.x` and written with
  `p.x = v` or `p.x += v`.
- A method is called as `p.name(args)`; `self` is the struct itself.
- `model Name:` is accepted exactly like `struct` in v0.

## Enums and match

Decided: DQ-18.

```
enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Empty

def area(s: Shape) -> f64:
    match s:
        case Circle(r):
            return 3.14159 * r * r
        case Shape.Rect(w, h):
            return w * h
        case Empty:
            return 0.0
```

- A variant is built with `Shape.Circle(1.0)` or `Shape.Empty`. Payloads are positional.
- Patterns: `_` (anything, no binding), a literal (`0`, `-1`, `"a"`, `True`), a name (binds the whole
  value), or a variant with names or `_` for its payload.
- `match` on an **enum, `Option`, `Result` or `bool`** must be exhaustive: every variant covered, or a
  `_` or name arm (E0405 otherwise). Matching on numbers or strings needs a `_` or name arm.
- Arms are tried from top to bottom. A pattern that does not fit the matched type is E0412.

## Lists

Decided: DQ-19.

`list[T]`; literal `[1, 2, 3]` (all items one type); `xs[i]` and `xs[i] = v`; `len(xs)`;
`xs.append(v)`. Indexes count from 0. An index outside `0 .. len - 1`, including a negative one, is a
runtime error (E0502). An empty list `[]` takes its type from the expected type (an annotation,
a parameter, a return type); with none it is E0406.

```
primes: list[i64] = []
primes.append(2)
print(len(primes), primes[0])
```

## Optional values and errors

Decided: DQ-20.

`Option[T]` has the variants `Some(x)` and `Nothing`. `Result[T, E]` has `Ok(x)` and `Err(e)`. They
are built with those names and taken apart with `match`. There are no exceptions (only those of Python, see `try` in the additions for v0.6) and no `?`
operator in v0. A runtime error stops the program with an E05xx message.

```
def find(xs: list[i64], target: i64) -> Option[i64]:
    for i in range(len(xs)):
        if xs[i] == target:
            return Some(i)
    return Nothing
```

`Nothing` and `Err(...)` get their full type from the expected type. Without one it is E0406.

## Built-in functions

| Name | Meaning |
| --- | --- |
| `print(a, b, ...)` | writes its arguments, separated by spaces, then a newline. Takes numbers, `bool`, `str`, `None`, and lists, structs and enums of those. |
| `str(x)` | the text `print` would write for `x` |
| `len(x)` | the length of a `list` or a `str`, as `i64` |
| `range(...)` | only in `for` |
| `abs(x)` | absolute value of a number |
| `min(a, b)`, `max(a, b)` | smaller or larger of two numbers of the same type |
| `sqrt(x)` | square root of an `f32` or `f64`; a negative argument is E0505 |
| `i8(x)` ... `u64(x)`, `f32(x)`, `f64(x)`, `int(x)`, `float(x)` | numeric conversion |
| `grad(f)` | the gradient function of `f`: it has the same type as `f`. Creating it works, calling it is E0506 in v0 |

Floats print like Python's (`2.0`, `0.1`, `1e-05`); an `f32` prints its shortest text that reads
back as the same `f32`.

## AI syntax (syntax and type rules only in v0)

Decided: DQ-26, DQ-27, DQ-28.

```
model Net:
    w: Tensor[f32, 784, 10]
    b: Tensor[f32, 10]

    def forward(self, x: Tensor[f32, B, 784]) -> Tensor[f32, B, 10]:
        return x @ self.w + self.b      # parsed and typed as a tensor expression; not run

par for i in range(n):                  # sequential in v0
    ...
```

- `Tensor[dtype, d1, d2, ...]`: a numeric dtype, then one or more dimensions, each an integer
  literal or a name (a symbolic dimension such as `B`). Annotations are checked for shape.
- No tensor values can be created and no tensor operation runs in v0; reaching one at runtime is
  E0506. Tensor operators are type-checked: `+ - * /` need two tensors of the same dtype and give the
  shape with more dimensions; `@` needs two 2-D tensors of the same dtype with equal inner
  dimensions, and gives `[rows of the left, columns of the right]` (a mismatch is E0401).
- `grad(f)` returns a function with the same signature as `f`. In v0 you can create and store it, but
  calling it is E0506.

## v0.2 additions

### Modules (DQ-36)

A file is a module. Its name is its path from the main file's folder, with `/` written as `.` and
without `.scep`: `geometry/shapes.scep` is `geometry.shapes`. The standard library lives under `std`.

```python
import geometry.shapes  # qualified access: geometry.shapes.area(s)
from geometry.shapes import Shape, area
```

- Imports are written at the top level of a file (by convention first; an `import` inside a
  function is E0209). `import` makes the module's functions,
  constants, structs and enums usable as `a.b.name` (also in type annotations: `x: a.b.Point`);
  `from a.b import x, y` makes `x` and `y` usable unqualified.
- Only the main file needs `main`. Names of different modules never clash.
- Errors: E0306 module not found, E0307 import cycle, E0308 name not found in a module.

### Memory (DQ-31 to DQ-35)

Structs, lists, strings (and later maps and sets) are reference-counted heap objects; assignment
copies the reference, so `q = p` makes two names for one object, as before. Memory is freed the
moment the last reference goes away (no garbage-collector pauses); cycles are found by a cycle
collector. This changes no program's output. See docs/memory-model.md.

### `par for` (DQ-38)

`par for i in range(n):` runs iterations in parallel. Inside the body a program may assign only to
variables declared in the body and to `out[i]`, where `out` is a list declared outside and `i` is the
loop variable; any other write to an outer variable, field or list is E0415 "possible data race".
The check is conservative:

- a value computed from an outer variable (`row = grid[i]`) counts as shared: writing its items or
  fields, or calling a changing method (`append`, `add` ...) on it, is E0415;
- calling a function or method that changes one of its parameters (directly or through other calls)
  with shared data is E0415;
- `print`, reading stdin and file access are E0415 (their order would depend on the scheduling);
- a list that the body writes as `out[i]` may only be read as `out[i]` (or `len(out)`): any other read
  of it (`out[i - 1]`, `total(out)`) is E0415. If two different names are the same list at run time, the
  loop runs on one thread, in order;
- the loop variable cannot be assigned;
- `return`, and `break` of the `par for` itself, are E0416 "not allowed in a `par for` body".

```python
out: list[f64] = []
for i in range(n):
    out.append(0.0)
par for i in range(n):
    row = grid[i]          # reading shared data is fine
    out[i] = sum_of(row)   # each iteration writes its own item
```

The iterations of `range(n)` or `range(a, b)` run on a thread pool (one thread per logical core;
`SCEPTER_THREADS` overrides). A `par for` over a list, with a step, over `u64`, or inside another
`par for` runs on one thread. The result is the same as running the iterations in order.

### Standard library and list methods (DQ-41 to DQ-44)

The standard library is a set of `std.*` modules written in Scepter (`stdlib/std/`): `std.math`,
`std.string`, `std.fmt`, `std.io`, `std.fs`, `std.time`, `std.random`, `std.env`, plus `dict` and
`set` (see docs/stdlib/). Names that start with `__` and appear in `stdlib/intrinsics.txt` are
intrinsics: calls into the runtime that only the standard library should use.

Lists have these methods besides `append` (all checked like ordinary calls):

```python
xs.pop() -> T                 # E0502 "index out of range" if the list is empty
xs.insert(i: i64, v: T)       # negative i counts from the end; out of range is clamped
xs.remove(v: T) -> bool       # the first item equal to v; False if there is none
xs.index(v: T) -> i64         # -1 if absent
xs.contains(v: T) -> bool
xs.sort()                     # stable; items must be numbers or str
xs.reverse()
xs.clear()
xs.extend(ys: list[T])
xs.copy() -> list[T]
```

`remove`, `index` and `contains` need items with `==` (numbers, `bool`, `str`), and `sort` needs
items with an order (numbers, `str`); anything else is E0407.

`dict[K, V]` and `set[T]` are built-in types (DQ-45). Keys and items are integers, `bool` or `str`
(otherwise E0303). An empty one takes its type from the context: `m: dict[str, i64] = dict()`,
`s: set[i64] = set()` (otherwise E0406). `m[k]` reads (E0507 "key not found" if missing),
`m[k] = v` adds or replaces, `len(m)` and `for k in m` work, and both remember insertion order.
Methods: dict `get -> Option[V]`, `get_or(k, default)`, `contains`, `remove -> bool`, `keys`,
`values`, `clear`, `copy`; set `add`, `contains`, `remove -> bool`, `items`, `clear`, `copy`.
Printing: `{"a": 1}`, `{1, 2}`, and `set()` for an empty set. Details: docs/stdlib/map.md.

### SIMD vectors (DQ-37)

`vec[T, N]` is a value of N lanes; T is `f32` or `f64`, N is 2, 4, 8 or 16.

```python
def dot(x: list[f32], y: list[f32]) -> f32:
    acc: vec[f32, 8] = vec_fill(0.0)
    for k in range(len(x) // 8):
        a: vec[f32, 8] = vec_load(x, 8 * k)  # x[8k], ... x[8k + 7]; E0502 if not all exist
        b: vec[f32, 8] = vec_load(y, 8 * k)
        acc += a * b  # + - * / lane by lane; a number fills all lanes
    return acc.sum()  # adds the two halves until one lane is left
```

`vec_store(xs, i, v)` writes the lanes to a list, `v[i]` reads one lane. The vector type of
`vec_load` and `vec_fill` comes from where the value goes (E0406 when nothing says it). Dividing by
zero gives inf or nan in that lane, not E0501. Only the compiler has vectors; the Python prototype is
frozen at v0.2.

## v0.3: tensors and gradients (Phase 4)

Replaces "AI syntax (syntax and type rules only in v0)" where they differ. The compiler implements this
section; the Python prototype is frozen at v0.2.

### Tensor types (DQ-51 to DQ-53)

```
tensor_type = "Tensor" "[" dtype { "," dim } "]" ;
dim         = INT | NAME | "?" | "*" NAME ;
dtype       = "f32" | "f64" | "i32" | "i64" ;
```

- An integer is a fixed size. A name is a dimension variable: in one function the same name is the same
  size. `?` is a size known only at run time. `*S` is any number of dimensions (at most one per type).
- `Tensor[f32]` has no dimensions: one number.
- Calling a function solves its dimension variables from the arguments: with
  `def f(x: Tensor[f32, B, N], w: Tensor[f32, N, M]) -> Tensor[f32, B, M]`, both `N` must agree.
- A mismatch that can be seen is an error at compile time: E0417 (shapes do not fit), E0418 (wrong
  number of dimensions), E0419 (dtypes differ). Sizes behind `?` are checked where a value reaches a type
  that says more: E0511 at run time.
- Elementwise operations broadcast: shapes are aligned at the last dimension and a size of 1 stretches.

### Tensor values (DQ-54, DQ-60)

`+ - * /`, comparisons (1.0 where true, 0.0 elsewhere), `-x`, `x ** p` with a number, `x @ y`. A number
next to a tensor takes its dtype. `b = a` shares the buffer; nothing one name does can be seen through
another. Functions and methods: docs/tensors.md.

### Gradients (DQ-55, DQ-56)

```python
def loss(w: Tensor[f32, N], x: Tensor[f32, B, N], y: Tensor[f32, B]) -> Tensor[f32]:
    d = x @ w - y
    return (d * d).mean()


dloss = grad(loss)  # the gradient for w
g = dloss(w, x, y)
r = value_and_grad(loss)(w, x, y)  # r.value, r.grad
s = grad(loss, wrt=[0, 1])(w, x, y)  # s.g0, s.g1
```

`f` returns a float or a tensor of one item. Integers are constants; floats, float tensors, and structs
and lists of them have gradients. Inside `f`, input and output are E0420, and `par for` and other
constructs without a derivative are E0421.

## v0.4: outline (Phase 4.5, in progress)

Planned for this release. Nothing here is implemented until its row says so; the sections above describe
what works today.

### SIMD vectors, extended (DQ-37, DQ-66)

Lanes may now be `i32` and `i64` as well as `f32` and `f64`, still 2, 4, 8 or 16 of them.

```python
def clamped_scale(x: list[f32], k: f32) -> f32:
    total: vec[f32, 8] = vec_fill(0.0)
    zero: vec[f32, 8] = vec_fill(0.0)
    i = 0
    while i + 8 <= len(x):
        v: vec[f32, 8] = vec_load(x, i)
        total = fma(select(v < zero, zero, v), vec_fill(k), total)
        i += 8
    return total.sum()
```

- `fma(a, b, c)` is `a * b + c` with one rounding instead of two, on float lanes.
- A comparison gives a **mask**: whole-number lanes of the same width, every bit set where it holds
  (so `-1`) and zero elsewhere. `vec[f32, 8] < vec[f32, 8]` gives `vec[i32, 8]`, and f64 gives i64.
- `select(mask, a, b)` takes `a` where the mask is not zero and `b` elsewhere.
- `& | ^` work on whole-number lanes. There is no `/` for them: one lane dividing by zero would stop
  the whole program, so convert to `f32` or `f64` first (E0407).
- `v.sum()`, `v.max()` and `v.min()` reduce to one number. A NaN lane wins in `max` and `min`.

### Doc comments (DQ-63)

`##` lines directly above a definition are its documentation, shown on hover in an editor. A single `#`
stays an ordinary comment. Nothing about `##` changes for the compiler; it only reaches the language
server.

### Formatting (DQ-61)

`scepter fmt <files or folders>` rewrites `.scep` files in the one layout below; `--check` only lists the
files that would change (exit code 1 if there are any), and `scepter fmt -` reads stdin and writes stdout.
A file with a syntax error is reported (exit code 65) and left alone.

- Four spaces per block. Two blank lines around top-level definitions, one before a method, one after the
  imports, none after the line that opens a block, never more than one elsewhere.
- One space around binary operators (`**` too), after commas and colons; none inside brackets, around the
  `=` of a keyword argument, or after a sign.
- Code fits in 100 columns where a bracket allows a break. What is inside moves to a line of its own; when
  that is still too long, every item gets one, with a comma after the last (not in type arguments and enum
  payloads, where the grammar has none). A comma after the last item asks for one item per line. An
  expression in a bracket breaks before its loosest operators. A line without a bracket stays long.
- Comments keep their place and their text: two spaces before one that follows code, a space after a single
  `#`, no spaces at the end. They do not count for the 100 columns.
- Parentheses and the spelling of numbers and strings are never changed.

Formatting never changes what a program means (the formatter compares the tokens and refuses otherwise),
and running it twice gives the same text as running it once.

## v0.5: outline (Phase 5, in progress)

Decisions DQ-67 to DQ-73. Each part gets its rules here when it is built.

### Source files (DQ-67)

A Scepter source file ends in `.scep`. Up to v0.4 it was `.sct`; v0.5 still took such files, with a warning. Since v0.6 they are
the error E0309, and `import geo` does not look for `geo.sct`. `scepter migrate` renames all files of a folder.

### Packed tensors (DQ-69, DQ-74)

`Tensor[packed, N, M]` holds numbers as a model file stores them, often with 4 to 8 bits each. `packed` is an item type of
tensors only, not a type of its own. Which format it is (`q4_k`, `f16` ...) is known when the program runs:
`x.format() -> str`. Allowed are `x.to_f32()`, `x.format()`, `size`, `ndim` and `numel`; anything else is E0419. A packed
tensor is usually a view of a file (docs/llm/files.md) and is never written to.

## v0.6: outline (Phase 6, in progress)

Decisions DQ-75 to DQ-80. Each part gets its rules here when it is built.

### Python (DQ-76)

How to use it is in docs/python.md. The rules:

```
python_import = "from" "python" { "." NAME } "import" as_name { "," as_name } NEWLINE
              | "import" "python" "." NAME { "." NAME } "as" NAME NEWLINE ;
as_name       = NAME [ "as" NAME ] ;
index         = "[" part { "," part } "]" ;          (* several parts, and slices: only for `py` *)
part          = expr | [ expr ] ":" [ expr ] [ ":" [ expr ] ] ;
```

- Every imported name is a constant of the type `py`. They are imported before `main` starts, in the order of the file; modules are never looked for
  on the disk by the compiler. `python` is not a name of a module of the program.
- `py` is a type like others: for variables, parameters, fields, `list[py]`. A value of it is one reference to an object of Python, and Atom Economy
  counts it.
- On a `py`, these give a `py`: a call with positional and named arguments, `x.name`, `x[...]`, all arithmetic, bitwise and comparison operators if one of
  the sides is a `py`, unary `-` and `~`. `len(x)` is an `i64`. `if`, `while`, `and`, `or`, `not` and `a if x else b` take a `py` as Python would. `for` goes
  through everything that it gives, one after the other, without a copy. `x.name = v` and `x[i] = v` work, and `x += v` is the operation in place of Python: lists and arrays
  change themselves.
- Into Python go: `py`, numbers, `bool`, `str`, `None`, `list`, `dict`, `set` and `Option` of such, tensors of f32, f64, i32 and i64, and a function of the program whose
  types go through. Anything else is E0401.
- Where a `py` is needed (a variable, a parameter, a field, `return`, an item, the other arm of `a if x else b`), such a value becomes one by itself. A list that is written there, or as an argument for Python, may hold different things.
- Where another type than `py` is needed, there is no conversion by itself (E0401). Explicit ones: the names of the number types, `int`, `float`,
  `bool`, `str`, `list[T](x)`, `dict[K, V](x)`, `Option[T](x)`, `orb.from_numpy(x)`, `orb.from_torch(x)`.
- An exception ends the program with E0514 and exit code 70, unless a `try` catches it (below). `std.python.attempt(f, ...)` gives `Result[py, PyError]` instead.
- `try: ... except PyError as e: ...` catches exceptions of Python (not `SystemExit`) that come up in the block: in it, in functions of the program that it calls, and in those that Python calls from there. The rest of the block is
  left out, open `with` blocks in it are closed, and the block below `except` runs. `e` is a `std.python.PyError`; `as e` may be missing. There is exactly one `except`, and only for `PyError`. Errors of the program (E05xx) are not caught.

```
try_stmt      = "try" ":" block "except" "PyError" [ "as" NAME ] ":" block ;
```

- In a `par for` nothing may be done with a `py`, and nothing with one in it may be turned into text (E0415), and `grad` of a function that does is E0420.

### Programs without `main` (DQ-75)

```
print("Hello, world!")
```

- Statements at the top level of the main file are the program. They run in the order of the file, after all constants have their values. `return` is E0208 there.
- With statements at the top level there is no `def main():` (E0304). In an imported file they are E0208: importing a module does not run anything. A module for Python runs them when Python imports it.
- **Variables.** What is assigned at the top level, not inside of an `if` or a loop, is a variable of the program. Functions can read it; they see the value that it has when they run. They cannot change it: a name that a function
  assigns is its own, as in Python, and reading it before that is E0301.
- A function that reads a variable may only be called below the line that gives it its first value, also through other functions (E0301). The compiler checks that, so it can also refuse a call that would never happen.
- **Constants.** In a file with such statements, `NAME: T = value` is a constant only if the value is made of numbers, texts and other constants and nothing assigns `NAME` again; otherwise it is a statement like the others, and in a type its name stands for any size. Only constants can be
  used in types.

### `with` (DQ-78)

How to use it is in docs/language/with.md. The rules:

```
with_stmt     = "with" context { "," context } ":" block ;
context       = expr [ "as" NAME ] ;
```

- `with a as x, b as y:` is `with a as x:` with a `with b as y:` in it.
- The value is a struct with `def __enter__(self) -> T:` and `def __exit__(self):`, an object of Python, or `orb.step()`; anything else is E0407. `NAME` is a variable of the block with what `__enter__` returns; if that is nothing, E0401.
- `__exit__` runs at the end of the block, before `return` (whose value is computed before), `break` and `continue` leave it, when `std.env.exit` is called, and when an error at run time ends the program, then before its message. For
  objects of Python it gets `None` three times.
- In a `par for` an error does not run them.

### Property tests (DQ-79)

How to use them is in docs/testing.md. The rules:

- `@property_test`, or `@property_test(cases=100, seed=0)` with whole numbers, above a function that returns a `bool`. In a program it has no effect. `scepter test` runs those of the main file.
- Parameters can have all types but `py`, `None` and `packed`; structs and enums if that is true for what is in them, or if there is a generator.
- `@generator` above a function without parameters: it makes the values of the type that it returns, one function for each type.
- A file with one of them needs no `main`. Wrong uses are E0310.

### Modules for Python (DQ-77)

How to use them is in docs/python-modules.md. The rules:

```
item          = { decorator } ( function | struct_def ) | ... ;
decorator     = "@" NAME [ "(" [ arg { "," arg } ] ")" ] NEWLINE ;
```

- `@export` stands without arguments, once, above a function or a struct (also a `model`); an unknown decorator, or one in the wrong place, is E0310. In a program it has no effect.
- `scepter build --python-module NAME file.scep` makes a module of what has `@export` in this file; imported files keep theirs for themselves. A file with one
  needs no `main` (no E0304); `main` itself cannot be exported.
- Parameters may have the types: integers, floats, `bool`, `str`, `py`, `list`, `dict` and `Option` of such, tensors of f32, f64, i32 and i64, and structs with `@export`. Results: these, `None` and
  `set`. The same for the fields of such a struct and for its methods without `_` in front. Other types are E0310.
- Arguments are not converted as by `int(x)`: only what is meant for the type is taken.
- An error at run time does not end the process: it is an exception (docs/python-modules.md has the table), and so is `std.env.exit`.

## Known gaps

What v0 deliberately does not have, or does only partly. Each item is either deferred on purpose
(with its target phase in `docs/design-questions.md`) or a limit of the prototype.

**Language, deferred on purpose**

- User-defined generics (DQ-21) and modules/imports (DQ-29): Phase 2.
- The `?` operator for `Result`/`Option` (DQ-20): Phase 2. Doc comments: Phase 2 or later.
- String interpolation (f-strings) (DQ-04): after v0.
- Tensor values and operations, real `grad`, `model` training, real parallel `par for`, and
  meaningful `comptime` (DQ-26 to DQ-28): later phases (Orb library, autodiff, parallel runtime).
- First-class functions and closures: a function name is only a value as the argument of `grad` or
  in a pipe. Passing functions around and anonymous functions are not in v0.

**Language, simply not there yet**

- No tuples, characters, string indexing, slicing, or `in` as an operator. (v0.2 adds `dict` and `set`.)
- No negative list indexes (an error, E0502). (v0.2 adds the list methods above.)
- No fixed-size arrays, no user-defined operators, no overloading, no default arguments for
  functions (only struct fields have defaults), no keyword arguments for functions.
- No non-ASCII identifiers (non-ASCII text is fine inside strings).
- A `for` loop over a list walks a copy of it.

**Meaning that Phase 2 must decide**

- **Memory model.** Structs, enums and lists behave like references (aliasing, as in Python). How
  that maps to real memory (Atom Economy) is the first big decision of Phase 2.
- **Integer overflow** is a runtime error here. A compiled release mode may want a different rule.
- `f32` is emulated by rounding after every operation; the C backend will use real 32-bit floats.
- **Printing floats** follows Python's shortest-round-trip format. The Rust compiler needs its own
  implementation with the same output.
- Recursion depth is limited to 2500 calls (E0504) in the prototype.

**Prototype limits (not language rules)**

- The lexer stops at its first error; the parser and checker report several.
- The prototype is a slow tree-walking interpreter: `fib(25)` takes about 2 seconds.

## Appendix: Errors

Code ranges: E01xx lexer, E02xx parser, E03xx names and scope, E04xx types, E05xx runtime, E06xx model files (in the
`Err` of `orb.io`; they do not stop the program).
The lexer stops at its first error. The parser reports several syntax errors in one run, at most 20 per
file (after the 20th it stops).

| Code | Title | Description |
| --- | --- | --- |
| E0101 | tab in indentation | A tab character appears in a line's indentation. Only spaces are allowed. |
| E0102 | unindent does not match any outer indentation level | A line dedents to a width that no open block uses. |
| E0103 | unterminated string | A string has no closing quote before the end of its line. |
| E0104 | unknown escape | A backslash is followed by a character that is not a valid escape. |
| E0105 | invalid number literal | Bad `_` separator, bad digit for the base, or an invalid or mismatched type suffix. |
| E0106 | unexpected character | A character that cannot start any token, such as `$`, `!` alone, `\` or a non-ASCII letter. |
| E0107 | unbalanced bracket | An unmatched or unclosed `(`, `[` or `{`. |
| E0108 | reserved word | A word reserved for a future version is used as a name. |
| E0201 | unexpected token | The parser found a token the grammar does not allow here. The label says what was expected. |
| E0202 | expected an indented block | A `:` that opens a block is not followed by an indented line. |
| E0203 | unexpected indent | A line is indented deeper than the code before it, outside a block. |
| E0204 | invalid assignment target | The left side of `=` is not a name, an index or a field. |
| E0205 | chained comparison | `a < b < c`. Comparisons cannot be chained; use `and`. |
| E0206 | expected a type | A type was expected, for example after `:` or `->`. |
| E0207 | invalid pattern | A `case` pattern is not one of the allowed forms. |
| E0208 | statement not allowed at the top level | A statement at the top level of an imported file, or a `return` there. |
| E0209 | not supported yet | Syntax that is reserved but not part of v0, such as a user-defined generic. |
| E0210 | nested too deeply | Expressions or blocks nested more than 100 levels deep (a guard against stack overflow). |
| E0301 | undefined name | A name that is not a variable, function, type or built-in in this scope. |
| E0302 | name already defined | A duplicate function, type, field, variant or parameter, or an annotation on a visible variable. |
| E0303 | unknown type | A type name that does not exist. |
| E0304 | no `main` function | The program has neither `def main():` nor statements at the top level, or both. |
| E0305 | `break` or `continue` outside a loop | |
| E0306 | module not found | An `import` names a module that has no file. |
| E0307 | import cycle | Modules import each other in a circle. |
| E0308 | name not found in module | `from m import x` or `m.x` where `m` has no `x`. |
| E0309 | old file extension | The file is called `.sct`. `scepter migrate` renames it to `.scep`. |
| E0310 | `@export` | A line with `@` that is unknown or in the wrong place, or something for Python with a type that Python cannot get. |
| E0401 | mismatched types | A value has a different type from the one required. |
| E0402 | wrong number of arguments | A call has too many or too few arguments. |
| E0403 | wrong return type | A `return` value does not match the declared return type. |
| E0404 | unknown field or method | The struct has no such field or method. |
| E0405 | non-exhaustive match | A `match` does not cover every variant. |
| E0406 | cannot infer type | An empty list, `Nothing` or `Err(...)` with no expected type. |
| E0407 | operator not supported | An operator is not defined for these operand types. |
| E0408 | condition is not bool | A condition or logic operand is not a `bool`. |
| E0409 | not callable | The called value is not a function, method or constructor. |
| E0410 | literal out of range | A number literal does not fit its type. |
| E0411 | missing return | A function with a return type can reach its end without returning. |
| E0412 | pattern does not fit | A `case` pattern does not match the matched value's type. |
| E0413 | cannot assign | Assignment to a constant or to something that is not assignable. |
| E0414 | missing field | A struct is constructed without a value for a field that has no default. |
| E0415 | possible data race | A `par for` body writes to something shared between iterations, or does input/output. |
| E0416 | not allowed in a `par for` body | `return`, or `break` of the `par for` itself. |
| E0417 | shapes do not fit | Two tensor shapes that an operation, a call or an assignment needs to agree. |
| E0418 | wrong number of dimensions | An operation needs a tensor with more or fewer dimensions. |
| E0419 | dtypes differ | Tensors of different element types meet, or an operation is not defined for one. |
| E0420 | input or output in a gradient | `grad` of a function that prints, reads or writes. |
| E0421 | no derivative | `grad` of something that cannot be differentiated. |
| E0501 | division by zero | `/`, `//` or `%` with a zero divisor. |
| E0502 | index out of range | A list index is negative or too large. |
| E0503 | integer overflow | A result does not fit its integer type. |
| E0504 | stack overflow | Recursion is too deep. |
| E0505 | invalid operation | A negative integer exponent, a zero `range` step, `sqrt` of a negative number, a shift too large. |
| E0506 | not implemented | Tensors and `grad` are syntax-only in v0. |
| E0507 | key not found | `m[k]` where the dict has no key `k` (use `m.get(k)` or `m.contains(k)`). |
| E0511 | shape mismatch | Tensor sizes that were only known at run time do not fit. |
| E0512 | built for another kind of processor | The program needs instructions that this processor does not have. Build it with `--portable`. |
| E0513 | the program has crashed | It used memory that is not its own, or an instruction that the processor does not have. Without `--unchecked` that is a mistake in Scepter. |
| E0514 | Python | An exception of Python that nobody caught, or there is no Python that can be used. |
| E0601 | cannot open | A model file is not there or cannot be read. |
| E0602 | not a model file | Another kind of file, or a version or byte order that is not supported. |
| E0603 | damaged file | A count, a position or a name in a model file is not possible. |
| E0604 | unsupported tensor type | A tensor is stored in a format that Scepter cannot read. |
| E0605 | unsupported architecture | The model is of a kind that Scepter cannot run. |
| E0606 | unusable configuration | Sizes of the model are missing or make no sense. |
| E0607 | unusable tokenizer | The tokenizer of a model is damaged, or of a kind that Scepter does not have. |
| E0608 | incomplete model | A tensor of a model is missing or has another shape than its configuration says. |
| E0609 | the session cannot do that | The model that guesses ahead has another vocabulary or remembers too little, early exit has no such layer, or the context is too small for a text without an end. |
