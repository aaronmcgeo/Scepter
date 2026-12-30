# Modules for Python, written in Scepter

A slow function of a Python program can be written in Scepter and imported like any other module:

```python
# fastmath.scep
import orb


## The squares of the distances between all rows.
@export
def distances(x: Tensor[f32, N, D]) -> Tensor[f32, N, N]:
    s = (x * x).sum(1).unsqueeze(1)
    return s + s.transpose(0, 1) - (x @ x.transpose(0, 1)) * 2.0
```

```text
scepter build --python-module fastmath fastmath.scep
```

That makes `fastmath.pyd` (Windows) or `fastmath.abi3.so` (Linux, macOS) in the current folder. Where Python finds modules, it finds this one:

```python
import fastmath
import numpy as np

d = fastmath.distances(np.random.rand(1000, 3).astype("float32"))
```

One file works with Python 3.10 and every later version. Nothing has to be installed next to it, and Scepter only where it is built. It is for the system
and, without `--portable`, for the kind of processor on which it was built.

## What Python sees

Everything in the file that has `@export` above it, functions and structs. What the file imports from other files of Scepter stays inside. A `main` is not
needed, and is ignored if there is one (names that every module has already, `Error` and those with `__` in front, are E0310): the same file can be a program that tries the functions out.

| In Scepter | From Python | To Python |
| --- | --- | --- |
| `i8` to `u64` | an `int` that fits, also of NumPy; otherwise `OverflowError` | `int` |
| `f32`, `f64` | `float` or `int` | `float` |
| `bool`, `str` | exactly these | the same |
| `list[T]` | everything that can be looped over, but no text and no dict | a new `list` |
| `dict[K, V]` | `dict` and what behaves like one | a new `dict` |
| `Option[T]` | the value, or `None` | the same |
| `Tensor[f32, ...]` (also f64, i32, i64) | an array of NumPy, a tensor of PyTorch, lists of numbers | an array of NumPy |
| a struct with `@export` | an object of its class | the same |
| `py` | anything | the same |

Arguments can have names, as in Python: `fastmath.scale(xs, by=2)`. An argument of the wrong type is a `TypeError` that names it. The text of `##` lines is what `help()`
shows.

**Tensors** are not copied on the way in if the array has the right kind of number and rows without gaps, and never on the way out. An array with decimals is no `Tensor[i64, ...]`: that is a
`TypeError`. A function does not change the array of its caller: when it writes into the tensor, it gets one of its own. An array that is the result itself can be written, unless something else still has the
same numbers (then `.flags.writeable` is false, and so it is for arrays in a list or a struct). For PyTorch: `torch.from_numpy(result)`.

If a function keeps an array, in a struct for example, it is still the memory of Python: what Python writes there later is seen in Scepter too. `x + 0.0` in Scepter or `x.copy()` in Python is a tensor of its own.

**Structs** become classes:

```python
## A point in the plane.
@export
struct Point:
    x: f64
    y: f64 = 0.0

    def length(self) -> f64:
        return sqrt(self.x * self.x + self.y * self.y)
```

`p = fastmath.Point(3, y=4)` makes one, `p.x` reads and writes a field, `p.length()` calls a method. Names with a `_` in front stay inside, but every field, also such a one, is an argument
of the class. All fields and methods without `_` need types from the table above. `copy` and `pickle` work: a copy has the same values in all fields. A class of Python can be made of it; its `__init__` calls
`super().__init__` with the arguments of the struct.

## Errors

An error in a function is an exception in Python, and the process goes on:

```text
>>> fastmath.pick(5)
Traceback (most recent call last):
  ...
scepter.IndexError: index out of range: the index is 5, but the list has 2 items (fastmath.scep, line 12)
  fastmath.scep:12
    return xs[i]
```

All of them are a `fastmath.Error`, and also what Python calls such an error: `IndexError`, `ZeroDivisionError`, `KeyError`, `OverflowError`, `RecursionError`, `MemoryError`, and `ValueError` for
shapes that do not fit. `e.code`, `e.file` and `e.line` say more. An exception of Python that comes up in a function goes through unchanged, and `std.env.exit(3)` is `SystemExit(3)`.

What a function had in memory when an error ended it is not given back (its arguments are). Do not use errors for things that happen all the time: return an `Option`.

## Threads

While a function runs, Python can do something else: its lock (the GIL) is free. Only a function that is over in no time keeps it, because giving it back would take longer than the function: one without loops that does nothing but compute with a few numbers. The compiler finds that out by itself. The function itself uses all cores in a `par for` and in tensors. Two threads of Python can call the
same module; one of them waits until the other is done, or until that one calls Python.

A module works in the main interpreter only, and not in a free-threaded Python (3.13t).

## Speed

Built modules are fast by themselves: `--release` is not needed. `--debug` builds one that also checks whole numbers for overflow and says when a recursion is too deep, like `scepter run`
without `--release`. `--overflow-checks` keeps only the checks for overflow, and the module stays fast ([overflow.md](overflow.md)). Built without `--debug`, a recursion that never ends ends Python too.

A call costs some time, so one with a whole array is better than a million small ones. The numbers are in [bench/phase6](../bench/phase6/python-modules.md).

## Giving it to others

The file can be copied to any computer with the same system; build it with `--portable` then. A package for `pip` needs it next to an `__init__.py`; Scepter does not make packages itself yet.
