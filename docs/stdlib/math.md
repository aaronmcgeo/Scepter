# std.math

`abs`, `min`, `max` and `sqrt` are built in. `std.math` adds:

| Name | |
| --- | --- |
| `PI`, `E`, `TAU` | constants |
| `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2(y, x)` | radians |
| `exp`, `log`, `log10`, `log2`, `pow(x, y)`, `hypot(x, y)` | `log(0.0)` is `-inf`, a negative argument gives `nan` (no error) |
| `floor`, `ceil`, `trunc`, `round` | return `f64`; `round` goes away from zero on halves (`round(2.5)` is `3.0`) |
| `clamp(x, lo, hi)`, `is_nan(x)`, `is_inf(x)`, `square(x)` | |
| `gcd(a: i64, b: i64) -> i64` | always >= 0 |

The functions call the same C library functions as CPython (on Windows they are loaded from the
Universal C Runtime), so compiled programs print the same digits as the prototype.
