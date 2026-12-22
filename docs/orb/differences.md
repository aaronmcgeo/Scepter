# Orb and PyTorch: what is different

| PyTorch | Orb | Why |
| --- | --- | --- |
| `loss.backward(); opt.step()` | `r = value_and_grad(loss)(m, x, y); orb.update(m, r.grad, opt)` | gradients are values, not state of the model |
| `model(x)` | `model.forward(x)` | Scepter has no callable objects |
| `nn.Linear(2, 3)` | `nn.linear(2, 3, seed)` | random numbers always come from a seed you give |
| `x.sum(dim=1)` | `x.sum(1)` or `x.sum(axis=1)`, always a literal | the shape is checked at compile time |
| `x[1:3]` | `x.slice(0, 1, 3)` | Scepter has no slice syntax yet |
| `x.add_(y)` | `x += y` | tensors are values; memory is reused when nobody else sees it |
| `clip_grad_norm_` then `step` | `AdamW(..., clip=1.0)` | |
| `model.eval()` | leave `dropout` out, or `p = 0` | no hidden mode |
| `x > 0` gives booleans | gives 1 and 0 of the item type of `x` | one kind of tensor less |

The same: names and shapes of the parameters, starting values of `Linear` (their distribution, not the
numbers), the formulas of all layers, losses and optimizers, broadcasting.
