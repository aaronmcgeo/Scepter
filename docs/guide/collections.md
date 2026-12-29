# Lists, dicts, sets

```python
xs = [5, 3, 9]
xs.append(1)
xs.sort()
print(xs, len(xs), xs[0], xs.contains(9))

words: list[str] = []
for w in ["red", "green"]:
    words.append(w + "!")
print(words)

ages: dict[str, i64] = dict()
ages["Ada"] = 36
ages["Bob"] = ages.get_or("Bob", 40) + 1
for name in ages:
    print(name, ages[name])

seen: set[i64] = set()
seen.add(3)
seen.add(3)
print(len(seen), seen)
# prints: [1, 3, 5, 9] 4 1 True
# prints: ["red!", "green!"]
# prints: Ada 36
# prints: Bob 41
# prints: 1 {3}
```

- An empty one needs a type: `xs: list[i64] = []`, `d: dict[str, i64] = dict()`, `s: set[str] = set()`.
- All items of a list have the same type. Keys and the items of a set are whole numbers, `bool` or `str`.
- An index counts from 0. One that is negative or too large is an error, and so is `d[k]` for a key that is not there; `d.get(k)` gives an `Option`.
- `b = a` is the same list twice; `a.copy()` is another one.
- `for x in xs` goes through the list as it was at the beginning, so the body may change it.

| List | |
| --- | --- |
| `append(v)` `insert(i, v)` `extend(ys)` | add |
| `pop()` `remove(v)` `clear()` | take away: the last one, the first that is equal, all |
| `sort()` `reverse()` | change the order; `sort` needs numbers or texts |
| `index(v)` `contains(v)` `copy()` | look: `index` is -1 if there is none |

| Dict | |
| --- | --- |
| `d[k] = v` `remove(k)` `clear()` | change |
| `d[k]` `get(k)` `get_or(k, default)` `contains(k)` | look |
| `keys()` `values()` `copy()` | lists of them, and another dict |

| Set | |
| --- | --- |
| `add(v)` `remove(v)` `contains(v)` `items()` `copy()` `clear()` | |

There is no `[x * 2 for x in xs]`: start with an empty list, and `append` in a loop. It is as fast.
