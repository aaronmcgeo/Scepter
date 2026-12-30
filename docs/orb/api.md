# Orb: API

Orb is Scepter's library for neural networks. It is written in Scepter (`stdlib/orb.scep`,
`stdlib/orb/`) on top of the tensor operations of the compiler (docs/tensors.md).

```python
import orb
from orb import data, nn, optim


model Net:
    a: nn.Linear
    b: nn.Linear

    def forward(self, x: Tensor[f32, B, N]) -> Tensor[f32, B, ?]:
        return self.b.forward(orb.relu(self.a.forward(x)))


def loss(net: Net, x: Tensor[f32, B, N], y: Tensor[i64, B]) -> Tensor[f32]:
    return orb.cross_entropy(net.forward(x), y)


def main():
    net = Net(nn.linear(2, 32, 1), nn.linear(32, 2, 2))
    opt = optim.AdamW(0.01)
    for step in range(100):
        with orb.step():
            x = orb.randn(step, 64, 2)
            y = (x.select(1, 0) > 0.0).to_i64()
            r = value_and_grad(loss)(net, x, y)
            orb.update(net, r.grad, opt)
    orb.save(net, "net.safetensors")
```

## orb

| Function | |
| --- | --- |
| `relu sigmoid gelu silu` | activations |
| `softmax log_softmax` | over the last dimension |
| `dropout(x, p, seed)` | use another seed for every call |
| `attention(q, k, v, causal)` | scaled dot-product attention |
| `mse_loss(x, target)`, `cross_entropy(logits, target)` | losses, averaged |
| `accuracy(logits, target)`, `tril(n)` | |

## Models

A model is a struct. Its parameters are the f32 tensors inside it, also in structs and lists.

| Function | |
| --- | --- |
| `orb.parameters(m)`, `orb.parameter_names(m)` | in the order of the fields; names as in PyTorch |
| `orb.set_parameters(m, tensors)` | the shapes must stay the same; every tensor stays on its device, so this is also how a model moves to the GPU |
| `orb.update(m, grads, opt)` | one step of an optimizer |
| `orb.save(m, path)`, `orb.load(m, path)` | safetensors files; loaded values go to the device the model is on |
| `orb.save_tensors(path, names, tensors)`, `orb.load_tensors(path, names)` | loading converts to f32 |

## orb.nn

`Linear Embedding LayerNorm RMSNorm Dropout CausalSelfAttention`, made with `linear(inputs, outputs,
seed)`, `linear_no_bias(...)`, `embedding(count, size, seed)`, `layer_norm(size)`, `rms_norm(size)` and
`causal_self_attention(size, heads, seed)`. Each has a method `forward`.

To write text one token at a time, `CausalSelfAttention.extend(x, cache)` computes only the new positions; `cache` is an
`nn.attention_cache()`, one for each layer ([tiny_gpt.scep](../../examples/ai/tiny_gpt.scep) shows it).

## orb.optim

- `SGD(lr, momentum=0.0, weight_decay=0.0)`
- `AdamW(lr, beta1=0.9, beta2=0.999, eps=1e-8, weight_decay=0.01, clip=0.0)`: `clip` above 0 limits the
  norm of all gradients together
- `cosine_lr(step, warmup, steps, top, low)`, `global_norm(grads)`, `clip_grad_norm(grads, most)`

An optimizer of your own is a struct with a method `step(self, params, grads)` that returns the new
parameters; all three are `list[Tensor[f32, *S]]`.

## orb.cpu

| | |
| --- | --- |
| `cpu.topology()` | the cores that the program may use: `kinds`, the fastest first, each with `level` (0 is the fastest), `count` and `threads`; `cores()` and `threads()` count all of them |

## orb.data

`shuffled(n, seed)`, `batch(order, k, size)`, `chars(text)` with `encode` and `decode`, and
`windows(tokens, rng, count, length)`.
