# Python on the outside

```python
def main():
    points = [Point(3.0, 4.0), Point(x=1.0, y=1.0)]
    for p in points:
        print(p, p.length())
```

Every value has a type that never changes, and you rarely have to write it. Hover over `points`.
