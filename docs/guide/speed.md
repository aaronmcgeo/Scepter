# Speed

1. **Build with `--release`.** Without it every check is on and nothing is optimized.
2. **Measure.** `stopwatch()` from `std.time`, or the whole program. Take turns with what you compare against, at least 15 times, and look at the median.
3. **Write plain loops.** They are compiled, and the compiler works on several numbers at a time where it can. Loops over lists with `for i in range(len(xs))` are nearly as fast as in C: whole programs take 5 to 20% longer in most cases.

```python
from std.time import stopwatch

w = stopwatch()
total = 0
for i in range(1000000):
    total += i % 7
print(total, w.elapsed_ms() < 5000.0)
# prints: 2999997 True
```

| When | Then |
| --- | --- |
| whole numbers could be too large | `--release --overflow-checks`: `scepter guide overflow` |
| the same work for many things | `par for`: `scepter guide parallel` |
| the program is for other computers | `--portable` |
| you want to know what the compiler did | `--vizier-report` |
| the program behaves the same every time | `--profile`, run it, then `--use-profile` |
| the loop is in Python | write it in Scepter, and import it there: `scepter guide modules` |

Memory needs no work from you: an object goes at once when nobody has it any more. Only objects that lead to each other in a circle have to wait for a collector, which runs now and then.
