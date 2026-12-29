# Several threads: `par for`

```python
def work(i: i64) -> f64:
    total = 0.0
    for k in range(1, 2000):
        total += 1.0 / f64(k * (i + 1))
    return total


out: list[f64] = []
for i in range(100):
    out.append(0.0)
par for i in range(100):
    out[i] = work(i)
print(out[0] > out[99])
# prints: True
```

`par for` runs the iterations of `range(n)` or `range(a, b)` on all cores. (With a step, or over a list, it runs on one.) The result is the same as with `for`.

The compiler makes sure that the threads do not get into each other's way. In the body you may write

- to variables that are made in the body,
- to `out[i]`, where `i` is the variable of the loop. Such a list may only be read as `out[i]` too, or `len(out)`.

Everything else that another iteration could see is E0415, also `print`, files, and Python. To add something up, store each part in `out[i]` and add in a second loop. There is no `return` and no `break` in the body.

It pays off when there is enough to do: starting the threads costs some microseconds. Tensors use all cores by themselves, without `par for`. `SCEPTER_THREADS=4` or `set_threads(4)` from `std.env` sets how many.
