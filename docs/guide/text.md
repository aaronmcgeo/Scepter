# Text

```python
from std.fmt import fixed, pad_left
from std.string import join, slice, split, to_float, upper

name = "Ada"
print("Hello, " + name + ", " + str(len(name)) + " letters")
print(upper(name), slice(name, 0, 2))
parts = split("3,4,5", ",")
print(parts, join(parts, " + "))
print(pad_left(fixed(3.14159, 2), 8))
match to_float("2.5"):
    case Ok(x):
        print(x * 2.0)
    case Err(why):
        print(why)
# prints: Hello, Ada, 3 letters
# prints: ADA Ad
# prints: ["3", "4", "5"] 3 + 4 + 5
# prints:     3.14
# prints: 5.0
```

- Texts have double quotes and end on the same line. `\n` is a new line, `\"` a quote.
- `len(s)` counts letters, not bytes: `len("äö")` is 2. A text never changes; functions give a new one.
- There is nothing like `f"{x}"`: put the parts together with `+` and `str(x)`.

`std.string` has `find contains count starts_with ends_with slice split split_whitespace join replace upper lower strip repeat is_digit is_alpha to_int to_float`, and
`std.fmt` has `fixed pad_left pad_right center zero_pad thousands hex bin`.
