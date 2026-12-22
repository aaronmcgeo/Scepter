# dict and set (built in)

`dict[K, V]` maps keys to values; `set[T]` holds distinct items. Both remember **insertion order**:
printing and looping go in the order keys were first added, on every platform. Keys and items must
be integers, `bool` or `str` (anything else is E0303).

An empty one needs its type from an annotation (like `[]`; otherwise E0406):

```python
counts: dict[str, i64] = dict()
seen: set[i64] = set()
```

## dict

| Operation | Does |
| --- | --- |
| `m[k]` | the value for `k`; E0507 "key not found" if there is none |
| `m[k] = v` | add or replace (a key that is already there keeps its place) |
| `m[k] += 1` | read, change, write back |
| `len(m)`, `for k in m` | size; the keys in order (a snapshot) |
| `m.get(k) -> Option[V]` | `Some(value)` or `Nothing` |
| `m.get_or(k, default) -> V` | the value, or `default` |
| `m.contains(k) -> bool` | |
| `m.remove(k) -> bool` | remove `k`; False if it was not there |
| `m.keys() -> list[K]`, `m.values() -> list[V]` | new lists, in order |
| `m.clear()`, `m.copy() -> dict[K, V]` | |

Printing: `{"a": 1, "b": 2}`; empty: `{}`.

## set

| Operation | Does |
| --- | --- |
| `s.add(v)` | add `v` (nothing happens if it is there) |
| `s.contains(v) -> bool`, `s.remove(v) -> bool` | |
| `len(s)`, `for v in s` | size; the items in order |
| `s.items() -> list[T]` | a new list, in order |
| `s.clear()`, `s.copy() -> set[T]` | |

Printing: `{1, 2, 3}`; empty: `set()`.

## Example: counting words

```python
import std.io
import std.string


def main():
    counts: dict[str, i64] = dict()
    for line in std.io.read_lines():
        for w in std.string.split_whitespace(line):
            counts[w] = counts.get_or(w, 0) + 1
    print(counts)
```

How it works: a compact table like CPython's dict (entries in insertion order plus an
open-addressing index); see `SCT_DEFINE_DICT` in `runtime/scepter_rt.h`. Objects that can refer to
each other through dicts are found by the cycle collector (docs/memory-model.md).
