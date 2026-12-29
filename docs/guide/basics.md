# Basics: values, variables, loops

```python
count = 3  # a whole number, i64
price = 2.5  # f64
name = "Ada"
ready = True
total = f64(count) * price
print(name, total, ready)
# prints: Ada 7.5 True
```

A variable gets its type from its first value and keeps it. You can write the type down: `small: u8 = 200`.

## Types

| Type | Values |
| --- | --- |
| `i64`, also `int` | whole numbers up to 9,223,372,036,854,775,807 and down to about the same below 0 |
| `i8` `i16` `i32`, `u8` `u16` `u32` `u64` | smaller ones, and ones without a sign |
| `f64`, also `float`, and `f32` | numbers with decimals |
| `bool` | `True`, `False` |
| `str` | text: `scepter guide text` |
| `list[T]`, `dict[K, V]`, `set[T]` | `scepter guide collections` |
| `Option[T]`, `Result[T, E]` | something that can be missing, or can go wrong: `scepter guide data` |
| `Tensor[f32, 3, 4]` | `scepter guide tensors` |

Between types you convert by hand: `f64(n)`, `i64(x)` (drops the decimals), `str(x)`. A number that does not fit is an error: `u8(300)`.

## Calculating

`+ - *` as usual. `/` is for numbers with decimals, `//` divides whole numbers and rounds down, `%` is the rest, `**` a power. `abs(x)`, `min(a, b)`, `max(a, b)` and `sqrt(x)` are always there, everything else is in `std.math`.

```python
from std.math import PI, round

print(7 // 2, 7 % 2, 2**10, 7.0 / 2.0)
print(round(PI * 100.0) / 100.0, max(3, 8))
# prints: 3 1 1024 3.5
# prints: 3.14 8
```

## If, while, for

```python
n = 27
steps = 0
while n != 1:
    if n % 2 == 0:
        n = n // 2
    else:
        n = 3 * n + 1
    steps += 1
print(steps, "steps")

for i in range(10, 0, -3):
    if i == 4:
        continue
    print(i)
kind = "many" if steps > 100 else "few"
print(kind)
# prints: 111 steps
# prints: 10
# prints: 7
# prints: 1
# prints: many
```

A condition is a `bool`: `if n != 0:`, not `if n:`. `==` compares numbers, `bool` and texts; for lists and structs compare what `str` makes of them. Between two numbers is `1 < n and n < 5`. Join them with `and`, `or`, `not`. A name that is first used in a block ends with that block, so give a variable a value before the `if` when you need it afterwards.
