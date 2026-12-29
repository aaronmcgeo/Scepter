# Functions and modules

```python
## The n-th number of Fibonacci.
def fib(n: i64) -> i64:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)


def show(title: str, n: i64):
    print(title + ":", n)


show("fib(20)", fib(20))
# prints: fib(20): 6765
```

- Parameters and the result have types. Without `->` a function gives nothing back.
- Every way through a function with `->` has to end with a `return`.
- Functions stand at the left edge, not in other functions, and are no values that you could keep in a variable.
- There are no default values, no arguments by name and no `*args`. (Structs have both: `scepter guide data`.)
- `##` above a function is its description; editors show it.
- Lists, dicts and structs are not copied when you pass them: the function sees the same object, and can change it.
- A function reads the variables at the top level of the file, and cannot change them.

## More than one file

`helpers.scep` next to your program is a module:

```text
import helpers                 # helpers.area(2.0)
from helpers import area       # area(2.0)
from std.math import PI, sin   # from the library
from python import numpy as np # from Python: scepter guide python
```

A file that is imported has only functions, types and constants. A constant has a type: `LIMIT: i64 = 100`. Statements at its top level are an error (E0208), because importing a module does not run anything.
