# std.fmt

There are no f-strings in v0.2: build text with `+`, `str(x)` and these functions.

| Function | Result |
| --- | --- |
| `fixed(x: f64, digits) -> str` | exactly `digits` digits after the point, correctly rounded from the real binary value (`fixed(2.675, 2)` is `"2.67"`, ties go to even: `fixed(0.5, 0)` is `"0"`) |
| `pad_left(s, width)`, `pad_right(s, width)`, `center(s, width)` | spaces added to reach `width` characters (longer strings are unchanged) |
| `zero_pad(n: i64, width) -> str` | zeros after the sign: `zero_pad(-7, 3)` is `"-07"` |
| `hex(n)`, `bin(n) -> str` | `"0xff"`, `"-0b11"` (like Python) |
| `thousands(n) -> str` | `"1,234,567"` |

```python
import std.fmt

print(std.fmt.pad_left(std.fmt.fixed(3.14159, 2), 8))  # "    3.14"
```

`print` itself writes floats in Python's shortest form (`0.1`, `1e+16`). Both `print` and `fixed`
compute the exact decimal expansion in the runtime, so the output is the same on every platform.
