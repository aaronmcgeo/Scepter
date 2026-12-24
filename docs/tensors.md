# Tensors

`Tensor[f32, B, 784]` is a table of 32-bit floats with `B` rows and 784 columns. The compiler knows the
shape of every tensor and rejects operations that do not fit.

| Written | Means |
| --- | --- |
| `784` | exactly this size |
| `B` | a size with a name: the same everywhere in one function, and usable as a number in it |
| `?` | known only when the program runs |
| `*S` | any number of dimensions |

Item types: `f32`, `f64`, `i32`, `i64`. `packed` stands for numbers as a model file stores them
([quantization.md](quantization.md)); `.to_f32()` turns them into ordinary ones.

```python
import orb


def layer(x: Tensor[f32, B, N], w: Tensor[f32, N, M]) -> Tensor[f32, B, M]:
    return x @ w
```

```text
error[E0417]: tensor shapes do not fit for `@`
  = help: matmul needs A[..., M, K] @ B[..., K, N]; got K=784 vs 128
```

| Error | Meaning |
| --- | --- |
| E0417 | sizes do not fit |
| E0418 | wrong number of dimensions |
| E0419 | item types differ |
| E0511 | a size behind `?` turned out wrong at run time |

## Values

A tensor is a value: after `b = a`, changing `b[0]` does not change `a`. Both share memory until one of them
is written. Views (`transpose`, `slice`, `select`, `expand`, most `reshape`s) share it as well.

## Operations

`+ - * / **`, comparisons (1 where true, 0 elsewhere), `@`, `x[i]`, `x[i] = v`. A number next to a tensor
takes its item type. Smaller shapes stretch as in NumPy: aligned at the last dimension, size 1 repeats.

Methods, also as `orb.name(x, ...)`:

- **each item:** `exp log sqrt rsqrt sin cos tanh erf abs floor`, `maximum(y) minimum(y) pow(y)`,
  `orb.where(c, a, b)`
- **reduce:** `sum mean max min` with `()`, `(axis)` or `(axis, keepdim=True)`; `argmax(axis)`,
  `top(count)`: the positions of the largest items, largest first
- **shape:** `reshape(2, -1) flatten(first) transpose(a, b) permute(...) expand(...) unsqueeze(axis)
  squeeze(axis) slice(axis, start, end) select(axis, i)`, `orb.concat([a, b], axis) orb.stack([a, b], axis)`
- **positions:** `take(index) gather(axis, index) scatter_add(axis, index, values)`
- **make:** `orb.zeros(2, 3) ones full(v, 2, 3) arange(n) rand(seed, 2, 3) randn(seed, 2, 3) tensor([...])`,
  `x.zeros_like() ones_like() rand_like(seed)`
- **convert and read:** `to_f32() to_f64() to_i32() to_i64()`, `item() tolist() size(axis) numel() ndim()`

Axes and `keepdim` are written as literals, because the shape of the result depends on them.

## Memory

Buffers are counted like every other object and go to a pool for reuse. `with orb.step():` around one
training step gives buffers back that the step did not need. `orb.memory(0)` is the number of bytes in use,
`orb.memory(1)` the most so far, `orb.memory(3)` how often the program has asked the system for memory, for anything.

`--no-fuse` runs every operation on its own with the plain reference code; results must agree with the
fused program (`python tasks.py orb-test`).
