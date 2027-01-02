# Python in Scepter

Every library of Python can be used in a Scepter program:

```python
from python import numpy as np, json
from python.matplotlib import pyplot as plt


def main():
    a = np.arange(6).reshape(2, 3)
    print(a.T, a[:, 1:].sum(), json.dumps([1, "two", None]))
    plt.plot([1, 4, 9])
    plt.savefig("squares.png")
```

Python has to be installed, 3.10 or newer, with the libraries that you want. Programs that do not use it know nothing of it: not
even the code for it is in them.

More programs are in [examples/python](../examples/python): a plot of a loss, a table of pandas that a model learns from, JSON
from the internet, and a race between two tokenizers.

## Importing

| | |
| --- | --- |
| `from python import json` | the module `json` |
| `from python import numpy as np, sys` | several, and with another name |
| `from python.os import path` | something in a module, or a module in a package |
| `from python.re import match as find` | a word of Scepter, here `match`, needs another name |
| `import python.os.path as p` | the same with the whole name; `as` is needed here |

They stand at the top of a file like all imports, and are imported when the program starts, in this order. The functions that Python has
without an import are in `builtins`: `from python import builtins`, then `builtins.sorted(xs)`.

## The type `py`

Everything that comes from Python has the type `py`. Nobody knows what it is before the program runs, so the compiler lets you do with it
what Python does: call it with `f(1, key=2)`, read and write `x.a` and `x[i]`, also `x[1:3]` and `x[0, ::2]`, calculate, compare, loop with
`for`, ask with `if x:`. The result is a `py` again. Words that Scepter keeps for itself are allowed as names after a point and in front of `=`:
`re.match(...)`, `f(type=int)`. `x += y` changes a list or an array itself, as in Python.

**Into Python** values go by themselves, wherever a `py` is needed: as arguments, in `x: py = 3`, in a `list[py]`. These can: numbers, `bool`, `str`, `None`, lists, dicts, sets, tensors, and `Option` (`Nothing` is `None`). Lists and
dicts are copied. A struct goes when you say so: `fields(p)` from `std.python` is a dict of it. In a list that you write in a call may be different
things: `f([1, "a", None])`.

**Out of Python** they go only by a conversion that you write. From there on the compiler checks the type again:

| | |
| --- | --- |
| `int(x)`, `float(x)`, `str(x)`, `bool(x)`, `f32(x)`, `u8(x)` ... | a number, a text |
| `list[f64](x)`, `list[list[str]](x)` | a list; everything in it is converted |
| `dict[str, i64](x)` | a dict |
| `Option[str](x)` | `Nothing` for `None` |
| `orb.from_numpy(x)`, `orb.from_torch(x)` | a tensor (see below) |

A number that does not fit is an error, as everywhere: `u8(np.int64(300))` in a debug build.

There is no `in`: write `x.__contains__(3)`. There are no tuples either, but `x[1, 2]` and what a function returns work: `f()[0]`.

## Exceptions

An exception that nobody catches ends the program. It shows the traceback of Python and the line of Scepter:

```text
Traceback (most recent call last):
  ...
json.decoder.JSONDecodeError: Expecting value: line 1 column 4 (char 3)

error[E0514]: an exception of Python: JSONDecodeError
 --> load.scep:7:12
  |
7 |     return json.loads(text)
  |            ^^^^^^^^^^^^^^^^ Expecting value: line 1 column 4 (char 3)
```

`try` catches it, as in Python:

```python
from python import json

try:
    data = json.loads(text)
    print(data["name"])
except PyError as e:
    print(e.kind, e.message)  # and e.traceback
```

It catches every exception of Python in the block, also one in a function of the program that is called there, or that Python calls from there. `e` is a `PyError` with three texts: `kind` is the
name of the exception, for example `"JSONDecodeError"`. `with` blocks on the way are closed.

There is only `except PyError`, once, and no `finally` or `else`; to go on differently for each kind, look at `e.kind`. **Errors of the program itself are not caught**: an index out of range, an overflow, a wrong
shape. They end the program as always. What else can fail in Scepter returns a `Result`. `sys.exit()` ends the program with its exit code.

If you want the exception of one call as a value, `attempt` gives a `Result`:

```python
from std.python import attempt

match attempt(json.loads, text):
    case Ok(data):
        print(data["name"])
    case Err(e):
        print(e.kind, e.message)
```

The function comes without its brackets, then its arguments, also with names. `try` and `attempt` catch the same exceptions.

## Tensors, NumPy and PyTorch

```python
import orb
from python import numpy as np, torch

a: Tensor[f32, ?, 3] = orb.from_numpy(np.ones([10, 3], dtype="float32"))
b = (a * 2.0).numpy()
```

- `orb.from_numpy(x)` takes everything that NumPy can make an array of, a DataFrame too. The numbers are **not copied** if they are of the wanted
  kind and in rows without gaps; otherwise they are. The type of the variable or parameter says which kind: `f32` if there is none, or `f64`,
  `i32`, `i64`. A number that does not fit into `i32` or `i64` is an `OverflowError`; a size in the type that does not fit is E0511.
- `t.numpy()` is an array in the memory of the tensor, without a copy. It can only be read, because tensors are values: nobody else may change them.
  `np.array(t)` is a copy that can be written.
- `orb.from_torch(x)` and `t.torch()` are the same for PyTorch. PyTorch has no tensors that can only be read. So do not write into the result of
  `t.torch()` with `add_()` and others: the tensor of Scepter changes too, and every one that shares its memory. `t.torch().clone()` is safe.
- A tensor as an argument is an array: `np.sin(t)`, `plt.plot(t)`.
- Memory lives as long as one of the two languages needs it.
- What changes in the array changes in the tensor that shares its memory. Copy first if you go on writing: `orb.from_numpy(x.copy())`.
- Python has no gradient: `grad` of a function that calls it is E0420.

## Functions of your program in Python

A function can be an argument, and Python calls it:

```python
def last_digit(n: i64) -> i64:
    return n % 10


builtins.sorted([31, 12, 23], key=last_digit)
```

Its parameters are converted as above. The wrong number of them is a `TypeError`. An exception of Python that the function does not catch goes back to Python, as from a function of Python: Python can catch it, and so can a `try` or an `attempt`
around the operation that called Python. If nobody does, it ends the program, with the line inside of the function. An error of the program itself, for example an index out of range, ends the program as everywhere else. Only the main thread of the program can call it: in a `ThreadPoolExecutor` it is a `RuntimeError`.

## Speed

Measured on an i3-1215U with Python 3.12, one million times each, with `--release`:

| | about |
| --- | --- |
| an operation: a call, an attribute, `+` | 0.2 to 0.4 µs |
| a function of Scepter, called by Python | 0.2 µs |
| a list into Python, or out of it | 0.06 to 0.1 µs per item |
| starting Python | 0.2 s, once |

So loops over single numbers belong into Scepter, and Python gets whole lists or tensors. For arrays no number is copied at all.

Python runs only one thread at a time; its lock (the GIL) is taken for each operation, or once for several in a row, and given back
before Scepter goes on alone. Threads of Python run in the meantime. In a `par for` nothing of Python is allowed (E0415): do it before or after the
loop.

## Which Python

The first of these that is there:

1. `SCEPTER_PYTHON`, the path of a `python.exe` or `python3`,
2. the virtual environment that is active (`VIRTUAL_ENV`), or the one of conda (`CONDA_PREFIX`),
3. on Windows `python`, `py -3`, `python3`; elsewhere `python3`, `python`.

It is asked when the program starts, not when it is built: a program can be given to somebody with another version. `scepter doctor` says which one
it is. With `scepter run`, modules (`.py`) next to the program are found. In a program that was built, set `PYTHONPATH` for that.

It has to be a normal Python for 64 bits. Not supported are free-threaded ones (3.13t), PyPy, and on Linux those without a library: on
Ubuntu and Debian install `libpython3.x`, for a Python of pyenv set `PYTHON_CONFIGURE_OPTS=--enable-shared` before `pyenv install`.
