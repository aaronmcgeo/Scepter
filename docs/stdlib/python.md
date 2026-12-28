# std.python

What a program needs around `from python import ...` ([docs/python.md](../python.md)).

| Name | |
| --- | --- |
| `attempt(f, ...) -> Result[py, PyError]` | calls the function `f` of Python with the other arguments, also with names; an exception is an `Err` |
| `PyError` | `.kind`, the name of the exception (`"ValueError"`), `.message`, and `.traceback` as Python would print it |
| `fields(x) -> py` | a struct as a dict of Python |

```python
from python import builtins
from std.python import attempt


def main():
    match attempt(builtins.int, "12x"):
        case Ok(n):
            print(n)
        case Err(e):
            print(e.kind, e.message)
```

`sys.exit()` in the function ends the program. It is new in v0.6 and not in the prototype.
