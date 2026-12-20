"""A scalar autograd engine (study guide Module 4), in the style of Karpathy's micrograd.

Every Value remembers which Values produced it and how, so backward() can apply the chain
rule from the output back to every input. The tests in test_engine.py are the full spec.
"""

from __future__ import annotations


class Value:
    """A scalar that tracks its gradient.

    data: the number.
    grad: d(output)/d(this value), filled in by backward(). Starts at 0.0.
    """

    data: float
    grad: float

    def __init__(self, data: float, _children: tuple[Value, ...] = (), _op: str = "") -> None:
        """Store `data`, set `grad` to 0.0, and remember the children and the op that produced
        this Value (a leaf has none). You will also need somewhere to keep this node's own
        backward step.
        """
        raise NotImplementedError("TODO(human)")

    # ---- arithmetic: a plain int or float operand is wrapped in a Value ----

    def __add__(self, other: Value | float) -> Value:
        """self + other"""
        raise NotImplementedError("TODO(human)")

    def __radd__(self, other: float) -> Value:
        """other + self, when other is a plain number: 1 + v"""
        raise NotImplementedError("TODO(human)")

    def __mul__(self, other: Value | float) -> Value:
        """self * other"""
        raise NotImplementedError("TODO(human)")

    def __rmul__(self, other: float) -> Value:
        """other * self: 2 * v"""
        raise NotImplementedError("TODO(human)")

    def __neg__(self) -> Value:
        """-self"""
        raise NotImplementedError("TODO(human)")

    def __sub__(self, other: Value | float) -> Value:
        """self - other"""
        raise NotImplementedError("TODO(human)")

    def __rsub__(self, other: float) -> Value:
        """other - self: 1 - v"""
        raise NotImplementedError("TODO(human)")

    def __truediv__(self, other: Value | float) -> Value:
        """self / other"""
        raise NotImplementedError("TODO(human)")

    def __rtruediv__(self, other: float) -> Value:
        """other / self: 1 / v"""
        raise NotImplementedError("TODO(human)")

    def __pow__(self, exponent: float) -> Value:
        """self ** exponent. The exponent is a plain int or float, never a Value."""
        raise NotImplementedError("TODO(human)")

    # ---- activation functions ----

    def relu(self) -> Value:
        """max(0, self). Gradient: 0 for negative inputs, 1 for positive ones."""
        raise NotImplementedError("TODO(human)")

    def tanh(self) -> Value:
        """Hyperbolic tangent of self."""
        raise NotImplementedError("TODO(human)")

    def exp(self) -> Value:
        """e ** self."""
        raise NotImplementedError("TODO(human)")

    # ---- the point of it all ----

    def backward(self) -> None:
        """Set this Value's grad to 1.0 and fill in .grad on every Value it depends on.

        A Value used more than once gets the SUM of the gradients from each use.
        """
        raise NotImplementedError("TODO(human)")
