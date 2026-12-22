# Lists (built in)

`list[T]` is a growable array. Besides indexing (`xs[i]`, `xs[i] = v`), `len(xs)` and `for x in xs`
(which walks a snapshot), lists have these methods:

| Method | Does |
| --- | --- |
| `xs.append(v)` | add `v` at the end |
| `xs.pop() -> T` | remove and return the last item; E0502 if the list is empty |
| `xs.insert(i, v)` | put `v` before position `i`; negative `i` counts from the end, out of range is clamped (as in Python) |
| `xs.remove(v) -> bool` | remove the first item equal to `v`; False if there is none |
| `xs.index(v) -> i64` | position of the first item equal to `v`, or -1 |
| `xs.contains(v) -> bool` | is there an item equal to `v`? |
| `xs.sort()` | sort in place, smallest first; stable (equal items keep their order) |
| `xs.reverse()` | reverse in place |
| `xs.clear()` | remove everything |
| `xs.extend(ys)` | append every item of `ys` (`xs.extend(xs)` doubles `xs`) |
| `xs.copy() -> list[T]` | a new list with the same items |

`remove`, `index` and `contains` need items that `==` works on (numbers, `bool`, `str`); `sort` needs
items with an order (numbers, `str`). Anything else is a compile error (E0407).

```python
xs = [5, 3, 9, 1]
xs.sort()  # [1, 3, 5, 9]
last = xs.pop()  # 9
xs.insert(0, 7)  # [7, 1, 3, 5]
print(xs.index(3), xs.contains(4))  # 2 False
```
