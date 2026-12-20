"""Neural network building blocks on top of Value (study guide Module 4).

The tests in test_nn.py are the full spec. Read STUDY.md for a walk-through.

A neuron computes  w . x + b  (a weighted sum plus a bias) and optionally applies ReLU.
A layer is several neurons that all look at the same inputs.
An MLP ("multi-layer perceptron") feeds the outputs of one layer into the next.
"""

from __future__ import annotations

import random

from micrograd.engine import Value


class Neuron:
    """One neuron: w . x + b, then ReLU if `nonlin` is True.

    Weights and bias start as Value(random.uniform(-1, 1)), so results depend on random.seed().
    """

    def __init__(self, n_inputs: int, nonlin: bool = True) -> None:
        self.w = [Value(random.uniform(-1, 1)) for _ in range(n_inputs)]
        self.b = Value(random.uniform(-1, 1))
        self.nonlin = nonlin

    def __call__(self, x: list[Value | float]) -> Value:
        # w . x + b. `wi * xi` works when xi is a plain float because Value wraps numbers.
        # sum(..., self.b) starts the running total at the bias instead of at 0.
        act = sum((wi * xi for wi, xi in zip(self.w, x, strict=True)), self.b)
        return act.relu() if self.nonlin else act

    def parameters(self) -> list[Value]:
        """The weights, then the bias."""
        return [*self.w, self.b]


class Layer:
    """n_out neurons, each one seeing the same n_in inputs."""

    def __init__(self, n_in: int, n_out: int, nonlin: bool = True) -> None:
        self.neurons = [Neuron(n_in, nonlin) for _ in range(n_out)]

    def __call__(self, x: list[Value | float]) -> Value | list[Value]:
        """One output per neuron. If the layer has exactly one neuron, return that single Value
        instead of a one-item list."""
        outs = [neuron(x) for neuron in self.neurons]
        return outs[0] if len(outs) == 1 else outs

    def parameters(self) -> list[Value]:
        return [p for neuron in self.neurons for p in neuron.parameters()]


class MLP:
    """A stack of Layers. MLP(3, [4, 4, 1]) maps 3 inputs -> 4 -> 4 -> 1 output.

    Every layer uses ReLU except the last one, which is linear (no activation).
    """

    def __init__(self, n_in: int, sizes: list[int]) -> None:
        if not sizes:
            raise ValueError("an MLP needs at least one layer")
        widths = [n_in, *sizes]  # [3, 4, 4, 1]: layer i maps widths[i] -> widths[i + 1]
        self.layers = [
            # The last layer is linear: ReLU would stop it from outputting negative numbers.
            Layer(widths[i], widths[i + 1], nonlin=(i != len(sizes) - 1))
            for i in range(len(sizes))
        ]

    def __call__(self, x: list[Value | float]) -> Value | list[Value]:
        current: list[Value | float] = x
        out: Value | list[Value] = []
        for layer in self.layers:
            out = layer(current)
            # A one-neuron layer returns a bare Value; the next layer needs a list again.
            current = [out] if isinstance(out, Value) else [*out]
        return out

    def parameters(self) -> list[Value]:
        return [p for layer in self.layers for p in layer.parameters()]
