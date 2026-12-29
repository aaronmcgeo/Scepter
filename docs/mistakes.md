# Common mistakes

What people write who are new to Scepter, what the compiler says about it, and how it is right. Examples without `def main():` are the inside of it, with their imports at the top of the file.
Every one is compiled in the tests of Scepter (`tools/ux_test.py`).

What the codes such as E0401 mean is in [errors.md](errors.md), or in a terminal: `scepter explain E0401`.

## Coming from Python

### Reading from the keyboard

```scep
name = input("Name? ")
```

> `read_line()` waits for a line: `from std.io import read_line`

```scep
from std.io import read_line, write

write("Name? ")
match read_line():
    case Some(name):
        print("Hello,", name)
    case Nothing:
        print("no input")
```

### Libraries of Python

```scep
import matplotlib.pyplot as plt
```

> it is a module of Python: `from python.matplotlib import pyplot as plt`

```scep
from python.matplotlib import pyplot as plt

plt.plot([1, 4, 9])
plt.show()
```

How that works is in [python.md](python.md).

### NumPy

```scep
import numpy as np
```

> it is a module of Python: `from python import numpy as np`; for tensors of Scepter: `import orb`

```scep
import orb

x = orb.ones(3)
print(x)
```

### Modules that come with Python

```scep
import json
```

> it is a module of Python: `from python import json`

```scep
from python import json

print(json.dumps([1, 2]))
```

### One thing out of a module

```scep
from datetime import date
```

> it is a module of Python: `from python.datetime import date`

```scep
from python.datetime import date

print(date.today())
```

### Another name for a module

```scep
import std.math as m
```

> write `import std.math`, and use the whole name

```scep
import std.math

print(std.math.sin(1.0))
```

### Random numbers

```scep
import random
```

> `rng(1).between(1, 6)` is a random number: `from std.random import rng`

```scep
from std.random import rng

r = rng(1)
print(r.between(1, 6))
```

### Modules of the standard library

```scep
import math
```

> write `import std.math`

```scep
import std.math

print(std.math.sin(1.0))
```

### Files

```scep
text = open("a.txt")
```

> `read_text("a.txt")` reads a whole file: `from std.fs import read_text`

```scep
from std.fs import read_text

match read_text("a.txt"):
    case Ok(text):
        print(text)
    case Err(why):
        print(why)
```

### Files, with `with`

```scep
with open("a.txt") as f:
    print(1)
```

> `read_text("a.txt")` reads a whole file: `from std.fs import read_text`

```scep
from std.fs import read_text

match read_text("a.txt"):
    case Ok(text):
        print(text)
    case Err(why):
        print(why)
```

### The other modules of Python

```scep
import os
```

> files are in `std.fs`: `from std.fs import read_text`

```scep
from std.fs import read_text

print(read_text("a.txt"))
```

### Arguments of the program

```scep
import sys
```

> `args` and `exit` are in `std.env`: `from std.env import args`

```scep
from std.env import args

print(args())
```

### Classes

```scep
class Dog:
    def bark(self):
        print("wuff")


def main():
    Dog().bark()
```

> use `struct`: it has fields and methods

```scep
struct Dog:
    name: str

    def bark(self):
        print(self.name, "says wuff")


def main():
    Dog("Rex").bark()
```

### Catching everything

```scep
from python import json

try:
    print(json.loads("[1"))
except:
    print("not JSON")
```

> `except PyError as e:` catches every exception of Python, and `e.kind` says which one it is; what else can fail returns a `Result`

```scep
from python import json

try:
    print(json.loads("[1"))
except PyError as e:
    print("not JSON:", e.message)
```

### Exceptions of your own

```scep
def half(x: i64) -> i64:
    if x % 2 != 0:
        raise ValueError("odd")
    return x // 2
```

> there are no exceptions: what can fail returns a `Result`, and `match` looks at it

```scep
def half(x: i64) -> Result[i64, str]:
    if x % 2 != 0:
        return Err("odd")
    return Ok(x // 2)


def main():
    match half(3):
        case Ok(y):
            print(y)
        case Err(why):
            print(why)
```

### Small functions

```scep
f = lambda x: x + 1
```

> functions are written with `def`, at the top level

```scep
def f(x: i64) -> i64:
    return x + 1


def main():
    print(f(1))
```

### Printing without a new line

```scep
print("a", end="")
```

> `write("a")` prints without a new line: `from std.io import write`

```scep
from std.io import write

write("a")
```

### Printing with something in between

```scep
print("a", "b", sep="-")
```

> `join(["a", "b"], "-")` puts texts together: `from std.string import join`

```scep
from std.string import join

print(join(["a", "b"], "-"))
```

### Text in single quotes

```scep
s = 'hi'
```

> texts have double quotes: `"hi"`

```scep
s = "hi"
```

### Values inside of a text

```scep
b = 5
print(f"b is {b}")
```

> put the parts together: `"b is " + str(b)`

```scep
b = 5
print("b is " + str(b))
```

### Values in a text, the old way

```scep
b = 5
print("b is %d" % b)
```

> put the parts together: `"n = " + str(n)`

```scep
b = 5
print("b is", b)
```

### `format`

```scep
b = 5
print("b is {}".format(b))
```

> put the parts together: `"n = " + str(n)`

```scep
b = 5
print("b is", b)
```

### Print without brackets

```scep
print "hi"
```

> write the brackets: `print("hi")`

```scep
print("hi")
```

### Methods of a text

```scep
s = "abc"
print(s.upper())
```

> `upper` is a function: `from std.string import upper`

```scep
from std.string import upper

s = "abc"
print(upper(s))
```

### Splitting a text

```scep
s = "a,b"
print(s.split(","))
```

> `split(s, ",")`, or `split_whitespace(s)`: `from std.string import split`

```scep
from std.string import split

s = "a,b"
print(split(s, ","))
```

### Repeating a text

```scep
print("ab" * 3)
```

> `repeat(s, 3)`: `from std.string import repeat`

```scep
from std.string import repeat

print(repeat("ab", 3))
```

### One character of a text

```scep
s = "abc"
print(s[0])
```

> `slice(s, 0, 1)` is the first character: `from std.string import slice`

```scep
from std.string import slice

s = "abc"
print(slice(s, 0, 1))
```

### A number from a text

```scep
x = int("5")
```

> `to_int(s)` is a `Result`, because the text may be no number: `from std.string import to_int`

```scep
from std.string import to_int

match to_int("5"):
    case Ok(x):
        print(x + 1)
    case Err(why):
        print(why)
```

### Rounding

```scep
print(round(2.5))
```

> `round` is in the standard library: `from std.math import round`

```scep
from std.math import round

print(round(2.5))
```

### The sum of a list

```scep
xs = [1, 2]
print(sum(xs))
```

> add in a loop: `total += x`

```scep
xs = [1, 2]
total = 0
for x in xs:
    total += x
print(total)
```

### Sorting

```scep
xs = [2, 1]
print(sorted(xs))
```

> `xs.sort()` sorts a list

```scep
xs = [2, 1]
xs.sort()
print(xs)
```

### Counting along a list

```scep
xs = [5, 6]
for i, x in enumerate(xs):
    print(i, x)
```

> a loop has one variable: `for i in range(len(xs)):`, and then `x = xs[i]`

```scep
xs = [5, 6]
for i in range(len(xs)):
    print(i, xs[i])
```

### A list from a loop

```scep
xs = [x * 2 for x in range(3)]
```

> start with an empty list, and `append` in a loop

```scep
xs: list[i64] = []
for x in range(3):
    xs.append(x * 2)
```

### Two lists together

```scep
xs = [1] + [2]
```

> `xs.extend(ys)` adds the items of another list

```scep
xs = [1]
xs.extend([2])
```

### Dictionaries

```scep
d = {"a": 1}
```

> an empty dict is `d: dict[str, i64] = dict()`, and `d["a"] = 1` adds to it

```scep
d: dict[str, i64] = dict()
d["a"] = 1
print(d)
```

### Dictionaries in several lines

```scep
d = {
    "a": 1,
```

> an empty dict is `d: dict[str, i64] = dict()`, and `d["a"] = 1` adds to it

```scep
d: dict[str, i64] = dict()
d["a"] = 1
print(d)
```

### Nothing

```scep
x = None
```

> a value that can be missing is an `Option`: `x: Option[i64] = Nothing`

```scep
x: Option[i64] = Nothing
print(x)
```

### The same object

```scep
x = 1
print(x is 1)
```

> write `==`

```scep
x = 1
print(x == 1)
```

### Checks

```scep
x = 1
assert x == 1
```

> write `if`, and end the program with `exit(1)`: `from std.env import exit`

```scep
from std.env import exit

x = 1
if x != 1:
    print("x is wrong")
    exit(1)
```

### Ending the program

```scep
exit(1)
```

> `exit` is in the standard library: `from std.env import exit`

```scep
from std.env import exit

exit(1)
```

### Starting `main`

```scep
def main():
    print("hi")


if __name__ == "__main__":
    main()
```

> remove these lines: `main` is started by itself

```scep
def main():
    print("hi")
```

## Types

### Parameters without a type

```scep
def add(a, b):
    return a + b


def main():
    print(add(1, 2))
```

> for example `a: i64`

```scep
def add(a: i64, b: i64) -> i64:
    return a + b


def main():
    print(add(1, 2))
```

### A function that gives something back

```scep
def add(a: i64, b: i64):
    return a + b


def main():
    print(add(1, 2))
```

> add `-> type` to the function, or remove the value

```scep
def add(a: i64, b: i64) -> i64:
    return a + b


def main():
    print(add(1, 2))
```

### Whole numbers and decimals

```scep
a = 1
b = 2.5
print(a + b)
```

> `f64(...)` around the whole number keeps the decimals, `i64(...)` around this one drops them

```scep
a = 1
b = 2.5
print(f64(a) + b)
```

### Numbers and texts

```scep
print("n = " + 5)
```

> turn the value into text with `str(x)`

```scep
print("n = " + str(5))
```

### Another type for a variable

```scep
x = 1
x = "a"
```

> `x` keeps the type of its first value: use another name

```scep
x = 1
y = "a"
```

### Lists with different things

```scep
xs = [1, "two"]
```

> all items of a list have the same type

```scep
xs = ["1", "two"]
```

### Empty lists

```scep
xs = []
```

> give the variable a type, for example `xs: list[i64] = []`

```scep
xs: list[i64] = []
```

### Conditions

```scep
x = 1
if x:
    print("yes")
```

> compare explicitly, for example `x != 0`

```scep
x = 1
if x != 0:
    print("yes")
```

### Dividing whole numbers

```scep
a = 7
print(a / 2)
```

> use `//` for integer division, or convert with f64(x) first

```scep
a = 7
print(a // 2)
```

### The name of the type of a text

```scep
s: string = "x"
```

> the type of a text is `str`

```scep
s: str = "x"
```

## Coming from C, Java or JavaScript

### Declaring variables

```scep
let x = 5
```

> leave it out: `x = 1`

```scep
x = 5
```

### The type in front

```scep
int x = 5
```

> leave the type out: `x = ...`

```scep
x = 5
```

### Counting up

```scep
i = 0
i++
```

> write `i += 1`

```scep
i = 0
i += 1
```

### And, or

```scep
if True && False:
    print("no")
```

> write `and`

```scep
if True and False:
    print("no")
```

### Or in a value

```scep
x = True || False
```

> write `or`

```scep
x = True or False
```

### Not

```scep
x = !True
```

> write `not x`

```scep
x = not True
```

### `true` and `false`

```scep
x = true
```

> write `True`

```scep
x = True
```

### `null`

```scep
x = null
```

> a value that can be missing is an `Option`: `x: Option[i64] = Nothing`

```scep
x: Option[i64] = Nothing
print(x)
```

### Comparing

```scep
x = 1
if x = 1:
    print("one")
```

> compare with `==`

```scep
x = 1
if x == 1:
    print("one")
```

### A choice in one line

```scep
b = 5
x = b == 5 ? 1 : 2
```

> write `a if condition else b`

```scep
b = 5
x = 1 if b == 5 else 2
```

### Blocks with braces

```scep
b = 5
if b == 5 {
    print(b)
```

> a block starts with `:`, and its lines are indented, without `{ }`

```scep
b = 5
if b == 5:
    print(b)
```

### Several cases

```scep
b = 1
switch b:
    print(b)
```

> write `match x:` with `case 1:` below it

```scep
b = 1
match b:
    case 1:
        print("one")
    case _:
        print("other")
```

### The length

```scep
xs = [1, 2]
print(xs.length)
```

> write `len(x)`

```scep
xs = [1, 2]
print(len(xs))
```

### Adding to a list

```scep
xs = [1, 2]
xs.push(3)
```

> write `.append(x)`

```scep
xs = [1, 2]
xs.append(3)
```

### Semicolons

```scep
x = 1;
```

> a line ends by itself, without `;`

```scep
x = 1
```

### Large numbers

```scep
x = 1,000
```

> numbers have no comma inside: `1000` or `1_000`

```scep
x = 1_000
```

## Small things

### The colon at the end

```scep
def main()
    print("hi")
```

> the line of `def` ends with `:`

```scep
def main():
    print("hi")
```

### Code beside a `main`

```scep
print("hi")


def main():
    pass
```

> put this into `main`, or take `def main():` away

```scep
print("hi")
```

### Calling `main`

```scep
def main():
    print("hi")


main()
```

> remove this line: `main` is started by itself

```scep
def main():
    print("hi")
```

### A block that is not indented

```scep
def main():
print("hi")
```

> indent the body, or write `pass`

```scep
def main():
    print("hi")
```

### One line further right than the others

```scep
x = 1
  y = 2
```

> all lines of a block start in the same column: use four spaces for each step

```scep
x = 1
y = 2
```

### Tabs

```scep
def main():
	print("hi")
```

> indent with spaces

```scep
def main():
    print("hi")
```

### A quote is missing

```scep
print("hi)
```

> strings must end on the line where they start

```scep
print("hi")
```

### Quotes from a word processor

```scep
print(“hi”)
```

> these are the quotes of a word processor; code needs plain ones: `"`

```scep
print("hi")
```

### A misspelled name

```scep
total = 1
print(totl)
```

> did you mean `total`?

```scep
total = 1
print(total)
```

### `else if`

```scep
b = 5
if b == 1:
    print(1)
else if b == 5:
    print(5)
```

> write `elif`

```scep
b = 5
if b == 1:
    print(1)
elif b == 5:
    print(5)
```
