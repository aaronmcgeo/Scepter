# std.time

| Name | |
| --- | --- |
| `now_ns() -> i64` | nanoseconds on a monotonic clock (only differences mean anything) |
| `sleep_ms(ms)` | wait |
| `stopwatch() -> Stopwatch` | starts now |
| `w.elapsed_ns() -> i64`, `w.elapsed_ms() -> f64`, `w.restart()` | |

```python
import std.time


def main():
    w = std.time.stopwatch()
    total = 0
    for i in range(1000000):
        total += i
    print(total, w.elapsed_ms() < 1000.0)
```
