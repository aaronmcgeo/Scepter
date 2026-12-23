# Study note: Orb and the demos (P4-M6, P4-M8)

**How it works.** Orb is ordinary Scepter code: open `stdlib/orb/nn.scep` and read `LayerNorm.forward`. Only
the tensor operations below it are built in. `orb.update(model, grads, opt)` collects the tensors of the
model, asks the optimizer for new ones and stores them; the compiler writes the function that walks your
struct.

**Key ideas**

- *Attention*: every position asks a question (query), offers a label (key) and an answer (value). `softmax`
  of query times key decides whose answers it listens to. The mask hides the future.
- *Cross-entropy*: minus the logarithm of the probability given to the right answer. Blind guessing among 65
  characters costs ln(65) = 4.17.
- *Adam*: keeps a running average of each gradient and of its square, and takes equal-sized steps.

**Three things to try**

1. Train `tiny_gpt.scep` with `--layers 1` and with `--layers 4`. Compare the test loss after 300 steps.
2. Write your own optimizer: a struct with a method `step`, for example plain gradient descent.
3. In `mlp_synthetic.scep`, replace `relu` by `gelu`, then remove it. What happens without any?
