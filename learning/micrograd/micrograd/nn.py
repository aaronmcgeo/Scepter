"""Neural network building blocks on top of Value (study guide Module 4).

The tests in test_nn.py are the full spec.
"""

from __future__ import annotations

from micrograd.engine import Value


class Neuron:
    """One neuron: w . x + b, then ReLU if `nonlin` is True.

    Weights and bias start as Value(random.uniform(-1, 1)), so results depend on random.seed().
    """

    def __init__(self, n_inputs: int, nonlin: bool = True) -> None:
        raise NotImplementedError("TODO(human)")

    def __call__(self, x: list[Value | float]) -> Value:
        raise NotImplementedError("TODO(human)")

    def parameters(self) -> list[Value]:
        """The weights, then the bias."""
        raise NotImplementedError("TODO(human)")


class Layer:
    """n_out neurons, each one seeing the same n_in inputs."""

    def __init__(self, n_in: int, n_out: int, nonlin: bool = True) -> None:
        raise NotImplementedError("TODO(human)")

    def __call__(self, x: list[Value | float]) -> Value | list[Value]:
        """One output per neuron. If the layer has exactly one neuron, return that single Value
        instead of a one-item list."""
        raise NotImplementedError("TODO(human)")

    def parameters(self) -> list[Value]:
        raise NotImplementedError("TODO(human)")


class MLP:
    """A stack of Layers. MLP(3, [4, 4, 1]) maps 3 inputs -> 4 -> 4 -> 1 output.

    Every layer uses ReLU except the last one, which is linear (no activation).
    """

    def __init__(self, n_in: int, sizes: list[int]) -> None:
        raise NotImplementedError("TODO(human)")

    def __call__(self, x: list[Value | float]) -> Value | list[Value]:
        raise NotImplementedError("TODO(human)")

    def parameters(self) -> list[Value]:
        raise NotImplementedError("TODO(human)")
