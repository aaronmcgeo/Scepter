# Start

A program is a file that ends in `.scep`:

```python
print("Hello, world!")
# prints: Hello, world!
```

```sh
scepter run hello.scep
```

That is all: no project, no `main`, no semicolons. `scepter run` builds the program, keeps it, and starts it; the second time nothing has to be built.

| | |
| --- | --- |
| `scepter run file.scep` | build and run, with all checks |
| `scepter run file.scep --release` | much faster, without the check for whole numbers that are too large |
| `scepter run file.scep -- one two` | with arguments for the program |
| `scepter build file.scep --release -o prog` | make a program that runs without Scepter |
| `scepter check file.scep` | only look for errors |
| `scepter fmt file.scep` | put it in order |
| `scepter test file.scep` | run its tests |
| `scepter explain E0401` | what an error means |
| `scepter doctor` | is everything there that Scepter needs? |

## If you know Python

You can read Scepter already. These are the largest differences:

- **Functions say their types:** `def area(w: f64, h: f64) -> f64:`. In a function they are found by themselves.
- **A variable keeps its type.** `x = 1` and then `x = "a"` is an error, found before the program runs.
- **Nothing is converted by itself.** `f64(n) * 1.5`, not `n * 1.5`, when `n` is a whole number.
- **Conditions are `True` or `False`:** `if len(xs) > 0:`, not `if xs:`.
- **What can go wrong is a value,** not an exception: see `scepter guide data`.

When you write something that only Python has, the message says what it is called here. `scepter guide mistakes` lists the typical ones.

## A program with functions

```python
def greet(name: str, times: i64):
    for i in range(times):
        print("Hello,", name)


greet("Ada", 2)
# prints: Hello, Ada
# prints: Hello, Ada
```

The lines at the left edge run from top to bottom. If you like it better, put them into `def main():`, which is started by itself.

Next: `scepter guide basics`.
