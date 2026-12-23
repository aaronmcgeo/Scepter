# Try this

```python
import orb


def main():
    x = orb.ones(2, 3)
    w = orb.ones(4, 5)
    y = x @ w
```

`x` has 3 columns and `w` has 4 rows, so the product does not exist. The last line is underlined at once. Make
it `orb.ones(3, 5)`, and hover over `y`: `Tensor[f32, 2, 5]`.
