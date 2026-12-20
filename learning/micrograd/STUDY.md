# micrograd: study notes

Study guide: Module 4. Code: [micrograd/engine.py](micrograd/engine.py) and
[micrograd/nn.py](micrograd/nn.py). Tests: `test_engine.py`, `test_nn.py`.
After this, watch Karpathy's micrograd video and compare it with this version.

## The idea

Training a neural network means nudging numbers (weights) to make a *loss* smaller. To know which
way to nudge each weight you need the **gradient**: how much the loss changes if that weight
increases a little. **Backpropagation** computes all gradients with the chain rule.

## How `Value` works, step by step

1. **Every `Value` remembers where it came from.** `a * b` creates a new `Value` holding the
   result, plus `_prev = (a, b)` and the operation. Running the forward pass therefore *builds a
   graph* of the whole computation.
2. **Every operation stores a tiny `_backward` function** that knows one local derivative:
   - `a + b`: both inputs get the output's gradient unchanged;
   - `a * b`: `a` gets `b.data * out.grad`, `b` gets `a.data * out.grad`;
   - `a ** n`: `a` gets `n * a**(n-1) * out.grad`; `relu`, `tanh`, `exp` have their own rules.
3. **`-`, `/` are built from the others** (`a - b = a + (-b)`, `a / b = a * b**-1`), so they need
   no backward step of their own.
4. **`backward()`** (a) orders the graph so each node comes after the nodes it was computed from
   (a *topological sort*), (b) sets the output's grad to 1, (c) walks the order in reverse,
   calling every `_backward`.
5. **`+=`, never `=`**, in every `_backward`: a `Value` used twice (`x * x`) must receive the *sum*
   of both contributions. (`test_reused_node_accumulates_gradient` checks this.)

## How the network works

- `Neuron`: `w . x + b`, then ReLU unless it is the output neuron.
- `Layer`: several neurons looking at the same inputs. One neuron → returns a bare `Value`.
- `MLP(3, [4, 4, 1])`: layers 3→4→4→1; ReLU everywhere except the last layer.
- **Training loop** (see `test_mlp_learns_a_line_with_gradient_descent`): forward pass → loss →
  **zero the grads** → `loss.backward()` → `p.data -= learning_rate * p.grad`. If you forget to
  zero the grads they pile up from earlier steps.

## Key ideas

- **The chain rule, applied locally:** each node only knows its own derivative; multiplying by the
  gradient arriving from above composes them into the derivative of the whole function.
- **Gradient check:** the tests compare `backward()` with `(f(x+ε) - f(x-ε)) / 2ε`, which uses only
  the forward pass. Two independent methods agreeing is strong evidence both are right.
- This scalar engine is slow (one Python object per number). Real libraries do the same maths on
  **tensors**, which is what Scepter's Orb library will optimise.

## Three changes to try yourself

1. **`sigmoid()`:** `1 / (1 + exp(-x))`, built from existing operations (no new backward!), then
   again as its own op with derivative `s * (1 - s)`. Add it to `OPS` in `test_engine.py`.
2. **`log()`:** add `Value.log()` (derivative `1 / x`) and check it numerically like the others.
3. **Learn a curve:** train `MLP(1, [8, 1])` on `y = x**2` for `x` in `[-1, 1]`. Print the loss
   every 50 steps. What happens with learning rate 0.5? With 0.001? Why?

Run: `.venv\Scripts\python.exe -m pytest learning/micrograd`
