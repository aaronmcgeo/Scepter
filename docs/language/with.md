# `with`: something that has to end

A file has to be closed, a lock given back, a setting put back. `with` does that at the end of the block, on every way out of it:

```python
from std import fs

match fs.open("log.txt", "a"):
    case Err(e):
        print(e)
    case Ok(file):
        with file:
            file.write("started\n")
```

It works as in Python. `with x as y:` calls `x.__enter__()`, and `y` is what that returns. At the end it calls `x.__exit__()`:

- when the last line of the block is done,
- before `return`, `break` and `continue` leave it (the value of `return` is computed before),
- when the program is ended by `exit(...)` or by an error. The message of the error comes after it. If `__exit__` has an error too, the others are still closed, and the message is
  that of the first error.

`with a as x, b as y:` is the same as a `with b as y:` in a `with a as x:`; the last one is closed first.

## Your own

Every struct with these two methods can be used:

```python
from std.time import now_ns


## Says how long a block took.
struct Timed:
    what: str
    start: i64 = 0

    def __enter__(self) -> Timed:
        self.start = now_ns()
        return self

    def __exit__(self):
        print(self.what, (now_ns() - self.start) // 1000000, "ms")


with Timed("the loop"):
    total = 0
    for i in range(10000000):
        total += i
    print(total)
```

`__enter__` takes only `self` and may return anything; if it returns nothing, there is no `as`. `__exit__` takes only `self` and returns nothing. (In Python it is told about the exception. Scepter has none.)

The value may still be there after the block, for example in a list. It has to know itself that it is closed: `fs.File` then gives an error.

## What can be used

- a file from `std.fs`, as above: `fs.open` gives a `Result`, so take the file out of it with `match` first,
- **objects of Python**: `with builtins.open("a.txt") as f:`, `with torch.no_grad():` and all others,
- `with orb.step():`, for the memory of one step of training (docs/tensors.md).

Tensors, model files and memory on a GPU need no `with`: they are given back when nobody uses them any more.

In a `par for`, an error in one thread ends the program without `__exit__`: the other threads are still working with what would be closed.
