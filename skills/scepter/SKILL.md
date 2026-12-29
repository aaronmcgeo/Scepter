---
name: scepter
description: Write, run, test and debug programs in Scepter (.scep files), a compiled, statically typed language with Python syntax, tensors and gradients. Use it whenever a task has .scep files, the `scepter` command, or asks for a Scepter program.
---

# Scepter for coding agents

Scepter looks like Python and is not Python: it is compiled, and every value has a type that the compiler knows. Most mistakes come from writing Python that Scepter does not have. Read "What is different from Python" before you write code.

Do not guess. `scepter check file.scep` takes a moment and says what is wrong, where, and usually what to write instead.

```sh
scepter run file.scep                    # build and run, with all checks
scepter run file.scep --release          # optimized; whole numbers wrap instead of E0503
scepter run file.scep -- one two         # arguments for the program
scepter build file.scep --release -o prog
scepter check file.scep                  # only look for errors
scepter fmt file.scep                    # format it
scepter test file.scep                   # run its property tests
scepter explain E0401                    # what an error means
scepter guide                            # the manual, offline; `scepter guide tensors`
```

## A whole program

```python
from std.string import split_whitespace


## Counts how often each word is there.
def count_words(text: str) -> dict[str, i64]:
    counts: dict[str, i64] = dict()
    for w in split_whitespace(text):
        counts[w] = counts.get_or(w, 0) + 1
    return counts


struct Account:
    owner: str
    cents: i64 = 0

    def add(self, cents: i64) -> Result[i64, str]:
        if cents < 0:
            return Err("a negative amount: " + str(cents))
        self.cents += cents
        return Ok(self.cents)


a = Account("Ada")
match a.add(250):
    case Ok(now):
        print(a.owner, "has", now)
    case Err(why):
        print(why)
match a.add(-1):
    case Ok(now):
        print(a.owner, "has", now)
    case Err(why):
        print(why)
print(count_words("to be or not to be"))
# prints: Ada has 250
# prints: a negative amount: -1
# prints: {"to": 2, "be": 2, "or": 1, "not": 1}
```

Statements may stand at the top level, or in `def main():`, which is started by itself. Never both, and never call `main()`.

## What is different from Python

| Python | Scepter |
| --- | --- |
| `def f(a, b):` | types are written: `def f(a: i64, b: str) -> bool:`; no `->` means that it returns nothing |
| default values, `*args`, `f(b=1)` for functions | do not exist; only fields of a struct have defaults and names: `P(x=1.0)` |
| `x = 1`, then `x = "a"` | a variable keeps its type: E0401 |
| `xs = []`, `d = {}` | an empty one needs a type: `xs: list[i64] = []`, `d: dict[str, i64] = dict()`, `s: set[i64] = set()` |
| `{"a": 1}` | no such literal: `dict()`, then `d["a"] = 1` |
| `(1, 2)`, `a, b = f()` | no tuples: return a struct |
| `[x * 2 for x in xs]`, `lambda`, `map`, `sorted`, `sum`, `enumerate`, `zip`, `in` | a loop; `xs.sort()` sorts in place; `xs.contains(v)` |
| `if xs:`, `if n:` | conditions are `bool`: `if len(xs) > 0:`, `if n != 0:` |
| `1 / 2` | `/` is for floats; `//` for whole numbers; or `f64(a) / f64(b)` |
| `n * 1.5` with a whole number `n` | nothing is converted by itself: `f64(n) * 1.5` |
| `round(x)`, `math.pi` | `from std.math import round, PI`; `round` gives an `f64`: `i64(round(x))` |
| `f"{x}"`, `"%d" % n`, `.format` | `"x = " + str(x)`; `from std.fmt import fixed`, then `fixed(x, 2)` |
| `'text'`, `"""text"""` | only `"text"`, on one line |
| `s[0]`, `s[1:3]`, `s.split()`, `s.upper()` | functions: `slice(s, 0, 1)`, `split(s, ",")`, `upper(s)` from `std.string` |
| `xs[-1]`, `xs[1:3]` | `xs[len(xs) - 1]`; a loop, because lists have no slices |
| `None` for "nothing there" | `Option[T]`: `Some(x)` or `Nothing` |
| `raise`, `try` for your own errors | no exceptions: return a `Result[T, E]`, and look at it with `match` |
| `class`, inheritance | `struct` with methods; `enum` for one of several kinds; no inheritance |
| `import x as y` | only for modules of Python; `from std import math` or `from std.math import sin` for others |
| `global x` | functions read variables of the top level and cannot change them: pass a struct or a list |
| `print(a, end="")`, `sep=` | `from std.io import write`, then `write(text)` |
| `input()` | `from std.io import read_line`: an `Option[str]` |
| `x is None`, `assert`, `del`, `yield`, `async` | do not exist |
| `xs == ys` for lists, structs, enums, `Option` | `==` is for numbers, `bool` and texts: compare `str(xs) == str(ys)`, or item by item |
| `a < b < c` | `a < b and b < c` |
| a function in a function, or in a variable | functions stand at the left edge; they are no values, except in `grad(f)`, `x |> f`, and as arguments for Python |
| `round(2.5)` is 2 | 3.0: halves go away from zero |

The same as in Python: `True`, `False`, `if`/`elif`/`else`, `while`, `for x in xs`, `for i in range(a, b, step)`, `break`, `continue`, `a if c else b`, `and`/`or`/`not`, `//` and `%` (floor), `**`, `+=`, `# comments`, `print(a, b)`, indentation with 4 spaces. Also `len(s)` of a text (characters, not bytes), `range(5, 2)` is empty, `d[k] += 1`, dicts and sets keep the order in which things were added, lists in lists `[[1, 2], [3]]`, and `print` and `str` show everything nearly as Python does, only texts inside of something have double quotes: `2.0`, `[[1, 2], [3]]`, `{"a": 1}`, `Point(x=1.0)`.

## Types

- `i64` (also `int`), `i8 i16 i32`, `u8 u16 u32 u64`, `f64` (also `float`), `f32`, `bool`, `str`
- `list[T]`, `dict[K, V]`, `set[T]` (keys: whole numbers, `bool`, `str`), `Option[T]`, `Result[T, E]`
- A literal takes the type that is needed: `x: f64 = 1`, `y: u8 = 200`. Everything else is converted by hand: `f64(n)`, `i64(x)` (drops the decimals), `str(x)`.
- Only local variables get their type by themselves. Parameters, results and fields are written out.
- There are no generic functions: write one for each type that you need.
- Lists, dicts, structs and enums are **shared**: after `b = a` both names are the same object, as in Python. Use `xs.copy()` for another list. Numbers, texts and tensors are values.
- `for x in xs` walks through a snapshot, so the body may change `xs`.
- A name lives until the end of the block in which it was first assigned. Give a variable its first value before the `if` if you need it afterwards.

## Kinds, and values that can be missing

```python
from std.string import to_int

enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Empty


def area(s: Shape) -> f64:
    match s:
        case Circle(r):
            return 3.14159 * r * r
        case Rect(w, h):
            return w * h
        case Empty:
            return 0.0


def first_even(xs: list[i64]) -> Option[i64]:
    for x in xs:
        if x % 2 == 0:
            return Some(x)
    return Nothing


def total(texts: list[str]) -> Result[i64, str]:
    t = 0
    for s in texts:
        match to_int(s):
            case Ok(n):
                t += n
            case Err(why):
                return Err(why)
    return Ok(t)


print(area(Shape.Rect(2.0, 3.0)), area(Shape.Empty))
match first_even([1, 3, 8, 10]):
    case Some(x):
        print("found", x)
    case Nothing:
        print("none")
match total(["1", "2", "x"]):
    case Ok(t):
        print(t)
    case Err(_):
        print("one of them is no number")
# prints: 6.0 0.0
# prints: found 8
# prints: one of them is no number
```

An enum may contain itself without anything special: `enum Expr:` with `Num(f64)` and `Add(Expr, Expr)`. If only success or failure counts, return `Result[bool, str]` with `Ok(True)`.

`match` has to cover every variant, or end with `case _:`. For numbers and texts, `case _:` is always needed. There is no `if` in a `case`, and no `|`.

## Lists, dicts, sets

- `xs.append(v)`, `xs.pop()` (the last one, no argument), `xs.insert(i, v)`, `xs.remove(v)`, `xs.index(v)` (-1 if absent), `xs.contains(v)`, `xs.sort()` (numbers and texts only), `xs.reverse()`, `xs.extend(ys)`, `xs.clear()`, `xs.copy()`
- `d[k]` (E0507 if absent), `d.get(k)` (an `Option`), `d.get_or(k, 0)`, `d.contains(k)`, `d.remove(k)`, `d.keys()`, `d.values()`, `for k in d`
- `s.add(v)`, `s.contains(v)`, `s.remove(v)`, `s.items()`
- An index that is negative or too large is E0502 and ends the program.
- To sort structs, sort a list of numbers or texts and look the structs up, or write an insertion sort.

## The library (`std`)

| | |
| --- | --- |
| `std.string` | `find(s, sub) -> i64` (-1 if absent), `contains(s, sub) -> bool`, `count(s, sub) -> i64`, `starts_with(s, p) -> bool`, `ends_with(s, p) -> bool`, `slice(s, start, end) -> str`, `split(s, sep) -> list[str]` (with `""`: the characters), `split_whitespace(s) -> list[str]`, `join(parts, sep) -> str`, `replace(s, old, new) -> str`, `upper(s) -> str`, `lower(s) -> str`, `strip(s) -> str`, `repeat(s, n) -> str`, `is_digit(s) -> bool`, `is_alpha(s) -> bool` (all of its characters), `to_int(s) -> Result[i64, str]`, `to_float(s) -> Result[f64, str]` |
| `std.fmt` | `fixed(x, digits) -> str`, `pad_left(s, width) -> str`, `pad_right(s, width) -> str`, `zero_pad(n, width) -> str`, `thousands(n) -> str`, `hex(n) -> str`, `bin(n) -> str` |
| `std.math` | `PI`, `E`; `f64` in, `f64` out: `sin cos tan atan2 exp log log2 log10 pow hypot floor ceil round trunc clamp`; `gcd(a, b) -> i64`. `abs`, `min`, `max` and `sqrt` are built in |
| `std.io` | `read_line() -> Option[str]`, `read_lines() -> list[str]`, `write(text)`, `eprint(text)` |
| `std.fs` | `read_text(path) -> Result[str, str]`, `read_lines(path) -> Result[list[str], str]`, `write_text(path, text) -> Result[i64, str]`, `append_text(path, text) -> Result[i64, str]`, `exists(path) -> bool`, `remove(path) -> Result[bool, str]`, `open(path, "r") -> Result[File, str]` |
| `std.random` | `rng(seed)`; then `r.between(1, 6) -> i64` (both included), `r.below(n) -> i64`, `r.uniform() -> f64` (from 0 to below 1), `r.shuffle(xs)` for a `list[i64]` |
| `std.time` | `now_ns() -> i64`, `stopwatch()`; then `w.elapsed_ms() -> f64`; `sleep_ms(ms)`, `today()` |
| `std.env` | `args() -> list[str]`, `get(name) -> Option[str]`, `exit(code)` |

`from std.math import PI, sin` or `import std.math` with the whole name `std.math.sin(x)`. `upper`, `lower` and `is_alpha` know only the letters a to z.

**Your own modules:** `helpers.scep` next to the program is `import helpers` (`helpers.area(2.0)`) or `from helpers import area`. A file that is imported has only functions, types and constants, no statements (E0208). A constant has a type: `LIMIT: i64 = 100`.

## Tensors, gradients, Orb

The compiler checks shapes: `Tensor[f32, B, 784]` has `B` rows, and `B` is the same number everywhere in one function. `?` is a size that is only known when the program runs, `*S` any number of dimensions, `Tensor[f32]` a single number.

```python
import orb
from orb import nn, optim


model Net:
    a: nn.Linear
    b: nn.Linear

    def forward(self, x: Tensor[f32, B, N]) -> Tensor[f32, B, ?]:
        return self.b.forward(orb.relu(self.a.forward(x)))


def loss(net: Net, x: Tensor[f32, B, N], y: Tensor[i64, B]) -> Tensor[f32]:
    return orb.cross_entropy(net.forward(x), y)


def main():
    net = Net(nn.linear(2, 32, 1), nn.linear(32, 2, 2))
    opt = optim.AdamW(0.01)
    last = 0.0
    for step in range(200):
        with orb.step():
            x = orb.randn(step, 64, 2)
            y = (x.select(1, 0) > 0.0).to_i64()
            r = value_and_grad(loss)(net, x, y)
            orb.update(net, r.grad, opt)
            last = f64(r.value.item())
    print(last < 0.2)


# prints: True
```

A parameter does not need a model. This learns `y = 3x + 2` with a plain tensor:

```python
import orb


def loss(p: Tensor[f32, 2], x: Tensor[f32, N], y: Tensor[f32, N]) -> Tensor[f32]:
    d = x * p[0] + p[1] - y
    return (d * d).mean()


x = orb.randn(1, 64)
y = x * 3.0 + 2.0
p: Tensor[f32, 2] = orb.zeros(2)
for step in range(200):
    p = p - grad(loss)(p, x, y) * 0.1
print(abs(p[0].item() - 3.0) < 0.05, abs(p[1].item() - 2.0) < 0.05)
# prints: True True
```

- Shapes stretch as in NumPy: aligned at the last dimension, and a size of 1 repeats. A number, or a `Tensor[f32]` without dimensions, goes with every shape.
- `x.sum()` and `x.mean()` give a `Tensor[f32]` (one number), `x.sum(0)` takes dimension 0 away, `x[i]` and `x.select(axis, i)` take one away too. `.item()` makes an `f32` of a `Tensor[f32]`.
- A `model` is a struct: its fields may be tensors, other models, lists of them, numbers and texts. `nn.Linear` has `weight` and `bias`.
- `with orb.step():` around one step of training gives the memory of that step back sooner. Leaving it out changes no result, and what the body assigns to variables from outside stays.
- Make: `orb.zeros(2, 3) orb.ones(3) orb.full(0.5, 2, 3) orb.rand(seed, 2, 3) orb.randn(seed, 2, 3) orb.tensor([1.0, 2.0])` are `f32`; `orb.arange(n)` is `i64`
- Calculate: `+ - * / **`, `@` for matrices, `x.sum() x.mean(0) x.max(1, keepdim=True) x.argmax(1) x.exp() x.sqrt() x.reshape(2, -1) x.transpose(0, 1) x.slice(axis, start, end) x.select(axis, i) orb.concat([a, b], 0) orb.where(c, a, b)`
- Read: `x.item()` (one number), `x.tolist()`, `x[i]`, `x.size(0)`. Convert: `x.to_f32() x.to_i64()`
- `grad(f)(x)` is the gradient for the first argument, `value_and_grad(f)(x)` has `.value` and `.grad`. `f` returns one number (`Tensor[f32]`), and does not print.
- Axes are written as numbers, not as variables. Random functions take a seed first; use another one each time.
- `orb.save(m, "net.safetensors")`, `orb.load(m, "net.safetensors")`. Layers: `nn.linear(in, out, seed) nn.embedding(count, size, seed) nn.layer_norm(size) nn.causal_self_attention(size, heads, seed)`.

## Several threads

```python
def slow_square(i: i64) -> i64:
    t = 0
    for k in range(i):
        t += i
    return t


out: list[i64] = []
for i in range(1000):
    out.append(0)
par for i in range(1000):
    out[i] = slow_square(i)
print(out[999])
# prints: 998001
```

In a `par for`, write only to variables made in the body and to `out[i]`, where `i` is the loop variable. A list that is written like that may only be read as `out[i]` too. Everything else that others could see, and also `print`, files and Python, is E0415. There is no `return` and no `break` in it. Use `range(n)` or `range(a, b)`: with a step or over a list it runs on one thread.

## Libraries of Python

```python
from python import json, math as pymath

data = json.loads("[[1, 2, 3], 2.5]")
scores = list[i64](data[0])
print(scores[2] + 1, float(data[1]) * 2.0, float(pymath.sqrt(2)) > 1.41)
try:
    json.loads("[1")
except PyError as e:
    print(e.kind)
# prints: 4 5.0 True
# prints: JSONDecodeError
```

- `from python import numpy as np` works for every installed library (Python 3.10 or newer has to be there). Functions without an import: `from python import builtins`.
- What comes back has the type `py`. Convert it at once: `int(x) float(x) str(x) bool(x) list[f64](x) dict[str, i64](x)` (as Python's `int(x)`, so a text with digits works too); tensors: `orb.from_numpy(x)` and `t.numpy()`.
- `try` is only for Python: exactly one `except PyError as e:`, with `e.kind`, `e.message` and `e.traceback`. It does not catch errors of Scepter.
- The other way round, `@export` above a function and `scepter build --python-module NAME file.scep` make a module that Python can import.
- For numbers in loops, write them in Scepter: a call into Python costs much more than an addition.

## Closing things

`with x as y:` works for structs with `__enter__(self)` and `__exit__(self)`, for files of `std.fs`, for objects of Python, and for `orb.step()`.

## Tests

```python
def merged(a: list[i64], b: list[i64]) -> list[i64]:
    out = a.copy()
    out.extend(b)
    out.sort()
    return out


@property_test
def nothing_gets_lost(a: list[i64], b: list[i64]) -> bool:
    return len(merged(a, b)) == len(a) + len(b)


print(merged([3, 1], [2]))
# prints: [1, 2, 3]
```

`scepter test file.scep` makes up the arguments, 100 cases for each test, shows the smallest case that fails, and prints a `--replay` token to run it again. A test returns a `bool`. There is no `assert`. To keep the arguments in a range, calculate in the test (`abs(n) % 10`), or return `True` for cases that do not count.

## Errors and what to do

| Error | Usually |
| --- | --- |
| E0401 types differ | convert by hand: `f64(n)`, `str(x)`; or the variable had another type before |
| E0301 name not found | not imported, spelled wrong, or first assigned in a deeper block |
| E0406 type not known | an empty list, `Nothing` or `Err(...)` needs a type: `x: Option[i64] = Nothing` |
| E0407 no such method or operator | a method of Python that is a function here (`std.string`), or items that cannot be compared |
| E0408 condition is no `bool` | `if len(xs) > 0:` |
| E0405 `match` is not complete | add the missing `case`, or `case _:` |
| E0411 no `return` on some path | return something at the end too |
| E0415 possible data race | in a `par for`, write only to `out[i]` |
| E0417, E0418, E0511 shapes do not fit | look at the sizes in the message; `reshape` or `transpose` |
| E0502 index out of range, E0507 key not found | check `len(xs)`, or use `d.get(k)` |
| E0503 integer overflow | use `i64`, or smaller numbers. `--release` wraps without a word; `--release --overflow-checks` keeps the error |
| E0514 an exception of Python | `try: ... except PyError as e:` |

Exit codes: 0 all is well, 1 a property test failed, 2 a wrong command line, 65 the program has errors, 70 an error while it ran.

## Speed

- Measure with `--release`. Without it the program has every check and no optimization.
- Compare with something, take turns, run each at least 15 times, and give the median with the fastest and the slowest. `std.time.stopwatch()` measures inside of a program.
- Loops over lists and `range` are fast; there is no need to avoid them as in Python. Tensor operations use all cores by themselves.

## Be honest

- Run the program before you say that it works, and show what it printed. `scepter check` proves types, not results.
- If a test fails, correct the program and not the test. If you leave something out, say so.
- Give only numbers that you have measured, with the machine and the options.
- When Scepter lacks something (see the table above), say it and use what there is. Do not invent functions: if `scepter check` does not know a name, it does not exist. The full manual is `scepter guide`.
