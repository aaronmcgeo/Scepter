# Property tests

A test with an example says: for this list, the result is that. A property test says what is true for *all* lists, and Scepter looks for one for which it is not:

```python
def sorted(xs: list[i64]) -> list[i64]:
    ys = xs.copy()
    ys.sort()
    return ys


@property_test
def sorting_twice_changes_nothing(xs: list[i64]) -> bool:
    return str(sorted(sorted(xs))) == str(sorted(xs))
```

```text
> scepter test lists.scep
ok    sorting_twice_changes_nothing (100 cases)

1 passed, 0 failed
```

A test is a function with `@property_test` that returns a `bool`. It fails if that is `False`, and also if something in it ends with an error, for example an index out of range. The values of its parameters are made up from their types: 100 cases, from
small to large, with the numbers in which mistakes like to hide (0, -1, the largest one).

A file with tests needs no `main`. If it has one, `scepter test` does not run it; statements at the top level run first. The tests of imported files are not run. The exit code is 1 if a test fails.

## When a test fails

This function makes one sorted list of two, and forgets that `b` can end first:

```python
def merged(a: list[i64], b: list[i64]) -> list[i64]:
    out: list[i64] = []
    i = 0
    for x in a:
        while b[i] < x:
            out.append(b[i])
            i += 1
        out.append(x)
    while i < len(b):
        out.append(b[i])
        i += 1
    return out


@property_test
def merging_keeps_the_order(a: list[i64], b: list[i64]) -> bool:
    a.sort()
    b.sort()
    return in_order(merged(a, b))
```

A case that fails is run again with smaller and smaller values, until nothing can be left out:

```text
FAIL  merging_keeps_the_order, in case 11 of 100, made smaller in 14 steps:
  a = [0]
  b = []
  error[E0502]: index out of range: the index is 0, but the list has 0 items
    --> lists.scep:13:17
    while b[i] < x:
  again: scepter test lists.scep --replay merging_keeps_the_order:1
```

The last line runs exactly this case again, also tomorrow and on another computer. What the test prints is only shown then, and at the end of a search.

The same file gives the same cases every time. `--seed 7` gives others.

| | |
| --- | --- |
| `--cases 10000` | more cases for every test |
| `--seed 7` | other values |
| `--only sort` | only tests with this in their name |
| `--timeout 60` | how many seconds one case may take: 10 if you say nothing, 0 for no limit |
| `--replay name:token` | one case again |
| `--release` | faster, and without checks for overflow; `--overflow-checks` keeps them |

`@property_test(cases=1000, seed=3)` sets them for one test.

A case that never ends fails after 10 seconds, and a test that crashes the program fails too. The other tests still run, in a new program: statements at the top level run once more for that.

## Which values

| Type | Values, the simplest first |
| --- | --- |
| whole numbers | 0, 1, -1, 2 ... up to the largest and smallest of the type |
| `f32`, `f64` | whole numbers, halves and quarters, then any size; never `inf` or `nan` |
| `bool` | `False`, `True` |
| `str` | `""`, letters, then anything: umlauts, emoji, line ends, NUL |
| `list`, `dict`, `set` | empty, then up to 100 items |
| `Option`, `Result` | `Nothing` and `Ok` first |
| structs, enums | all fields; of an enum the variant that ends first, so that a tree does not grow for ever |
| `Tensor[f32, N, 3]` (also f64, i32, i64) | sizes from 1 to 6; `N` is the same in all parameters; numbers from -100 to 100 |

For your own rules write a function with `@generator`. It is used wherever a test needs a value of the type that it returns, also inside of a list or a struct. Generators in imported files count too, those of the
file itself more:

```python
from std.testing import integer, more, text


struct Account:
    name: str
    cents: i64


@generator
def some_account() -> Account:
    return Account(text(), integer(0, 1000000))
```

[std.testing](stdlib/testing.md) has `integer(low, high)`, `number()`, `between(low, high)`, `flag()`, `text()` and `more(count)` for them. What such a function draws is made smaller in the same way, without any work for you.

## What to test

- **There and back**: `decode(encode(x)) == x`.
- **Twice is once**: formatting, sorting, normalizing.
- **Against something simple**: a fast function and a slow one that is obviously right.
- **What is always true**: the sum of a part is not more than the sum of all; a sorted list has the same length.

Scepter tests itself like this: [tests/properties](../tests/properties).
