# std.string

Positions count **characters** (code points), like `len`. Case conversion and "whitespace" are
ASCII (space, tab, newline, carriage return, vertical tab, form feed). Strings are immutable: every
function returns a new string.

| Function | Result |
| --- | --- |
| `find(s, sub) -> i64` | position of the first `sub`, or -1 |
| `contains(s, sub) -> bool` | |
| `count(s, sub) -> i64` | non-overlapping occurrences (`count(s, "")` is `len(s) + 1`) |
| `starts_with(s, p)`, `ends_with(s, p) -> bool` | |
| `slice(s, start, end) -> str` | characters `start` up to `end`; negative counts from the end; clamped, as in Python |
| `split(s, sep) -> list[str]` | the pieces between separators (`split("a,,b", ",")` is `["a", "", "b"]`); an empty `sep` gives the characters |
| `split_whitespace(s) -> list[str]` | the words (no empty pieces) |
| `join(parts, sep) -> str` | |
| `replace(s, old, new) -> str` | every `old` replaced (an empty `old` leaves `s` unchanged) |
| `upper(s)`, `lower(s) -> str` | ASCII letters only |
| `strip(s)`, `lstrip(s)`, `rstrip(s) -> str` | without surrounding whitespace |
| `repeat(s, n) -> str` | |
| `is_digit(s)`, `is_alpha(s) -> bool` | ASCII; False for "" |
| `to_int(s) -> Result[i64, str]` | optional sign and digits; errors for anything else or out of range |
| `to_float(s) -> Result[f64, str]` | optional sign, digits, fraction, exponent (`"1.5e3"`); correctly rounded |

```python
from std.string import split, join, to_int

parts = split("3,4,5", ",")
print(join(parts, " + "))  # 3 + 4 + 5
match to_int(parts[0]):
    case Ok(n):
        print(n * 10)  # 30
    case Err(e):
        print(e)
```
