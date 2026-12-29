# Data: struct, enum, Option, Result

## `struct`: things that belong together

```python
struct Account:
    owner: str
    cents: i64 = 0

    def add(self, cents: i64):
        self.cents += cents


a = Account("Ada")
b = Account(owner="Bob", cents=500)
a.add(250)
print(a.owner, a.cents, b)
# prints: Ada 250 Account(owner="Bob", cents=500)
```

`x = a` gives the same account a second name, as in Python. There is no inheritance.

## `enum` and `match`: one of several kinds

```python
enum Shape:
    Circle(f64)
    Rect(f64, f64)
    Group(list[Shape])


def area(s: Shape) -> f64:
    match s:
        case Circle(r):
            return 3.0 * r * r
        case Rect(w, h):
            return w * h
        case Group(all):
            total = 0.0
            for one in all:
                total += area(one)
            return total


print(area(Shape.Group([Shape.Circle(1.0), Shape.Rect(2.0, 3.0)])))
# prints: 9.0
```

`match` has to answer every kind, or end with `case _:`. If you add a kind later, the compiler shows every place that does not know it yet.

## `Option`: something that can be missing

```python
def first_long(words: list[str], size: i64) -> Option[str]:
    for w in words:
        if len(w) >= size:
            return Some(w)
    return Nothing


match first_long(["a", "tree", "house"], 5):
    case Some(w):
        print("found", w)
    case Nothing:
        print("none")
# prints: found house
```

## `Result`: something that can go wrong

```python
from std.string import to_int


def half(text: str) -> Result[i64, str]:
    match to_int(text):
        case Ok(n):
            if n % 2 != 0:
                return Err(text + " is odd")
            return Ok(n // 2)
        case Err(why):
            return Err(why)


for t in ["8", "7"]:
    match half(t):
        case Ok(n):
            print(n)
        case Err(why):
            print("error:", why)
# prints: 4
# prints: error: 7 is odd
```

There are no exceptions, so you can see in the type of a function that it can fail. Only libraries of Python have them: `scepter guide python`.

A mistake in the program itself, like an index that is too large, ends it with a message and the place. `scepter guide errors` lists them.
