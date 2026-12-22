# std.random

A PCG32 generator (Melissa O'Neill, pcg-random.org), written in Scepter. The same seed gives the
same numbers in the prototype and in compiled programs, on every platform: `rng(42)` starts with
0xa15c02b7, 0x7b47f409, 0xba1d3330, like the reference `pcg32_srandom(42, 54)`.

| Name | |
| --- | --- |
| `rng(seed) -> Rng` | a generator (seed >= 0) |
| `r.next_u32() -> i64` | uniform in 0 .. 2^32 - 1 |
| `r.below(n) -> i64` | uniform in 0 .. n - 1, without modulo bias |
| `r.between(lo, hi) -> i64` | uniform in lo .. hi, both included |
| `r.uniform() -> f64` | in [0, 1) |
| `r.shuffle(xs: list[i64])` | Fisher-Yates, in place (lists of `i64` only: no generics in v0.2) |

```python
import std.random


def main():
    r = std.random.rng(2026)
    print(r.between(1, 6), r.uniform())
```

Not for cryptography.
