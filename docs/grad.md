# Gradients: `grad`

`grad(f)` is a function that computes the derivative of `f`. The compiler writes it, from the code of `f`.

```python
def loss(w: Tensor[f32, N], x: Tensor[f32, B, N], y: Tensor[f32, B]) -> Tensor[f32]:
    d = x @ w - y
    return (d * d).mean()


g = grad(loss)(w, x, y)  # for the first parameter
r = value_and_grad(loss)(w, x, y)  # r.value, r.grad
s = grad(loss, wrt=[0, 1])(w, x, y)  # s.g0, s.g1
```

- `f` returns one float, or a float tensor with one item.
- A parameter can be a float, a float tensor, or a struct or list of them. The gradient has the same type;
  numbers that are not floats are copied into it.
- `x.detach()` is `x` without a gradient.

## What has a derivative

Float arithmetic, `abs`, `min`, `max`, `sqrt`, the functions of `std.math`, all tensor operations except
those with whole-number or yes/no results, `if`, loops, calls, structs, and lists with `append` and `pop`.

| Not possible | Error |
| --- | --- |
| printing, files, input | E0420 |
| recursive functions, `par for`, `vec`, enums and `Option`, `dict`, `set`, `tolist`, a tensor made from a list of computed numbers | E0421 |

At a tie, `a.maximum(b)` shares the gradient between two tensors, as PyTorch does; next to a number it is
zero, so `relu` has gradient 0 at 0. `max` along a dimension shares it between equal items.

If the same struct object sits in two places of a model, each place gets its own part of the gradient.

## How it works

`compiler/scepter-vizier/src/ad.rs` turns SIR into SIR:

1. every call inside `f` is inlined;
2. it finds the **active** values: those that depend on the chosen parameters and influence the result;
3. it writes **the way forward**: the body of `f`, which also keeps what the way back needs;
4. it writes **the way back**: the blocks in reverse, each instruction replaced by its rule (`ad/rules.rs`).

Nothing records operations while the program runs. What must be kept is decided at compile time: a value
that never changes is used directly, one that is assigned again is copied, and one computed in a loop goes
on a list. A block that can be entered from several places remembers which one it was. Cheap elementwise
results are computed again instead of kept.

`scepter run --dump-sir file.scep` prints the result: look for `fn grad0.loss`.

## How it is tested

`python tasks.py orb-test` compares every operation with PyTorch, results and gradients, in f32 and f64, with
sizes the compiler knows and with `?`. In f64 each smooth gradient is also compared with finite differences.

A function that uses `grad` can itself be given to `grad` (tests/native/08_grad_of_grad.scep). A few
operations have no second derivative yet, slices among them; the compiler says so (E0421).
