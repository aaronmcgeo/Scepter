"""A scalar autograd engine (study guide Module 4), in the style of Karpathy's micrograd.

Every Value remembers which Values produced it and how, so backward() can apply the chain
rule from the output back to every input. The tests in test_engine.py are the full spec.
Read STUDY.md for a walk-through.

THE IDEA IN ONE PICTURE. Computing  L = (a * b + c) * w  builds a graph as it goes:

    a --\\
         (*) --> t1 --\\
    b --/              (+) --> t2 --\\
                  c --/              (*) --> L
                                w --/

Each arrow is remembered (in `_prev`). Each node also stores a tiny function, `_backward`, that
knows ONE local derivative, for example "for a product, d(out)/d(left) is the right operand".
backward() walks the graph from L back to the leaves and calls those functions in order, each
time multiplying by the gradient that arrived from above. That is the chain rule.
"""

from __future__ import annotations

import math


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
        self.data = data
        self.grad = 0.0
        self._prev = _children  # the Values this one was computed from (empty for a leaf)
        self._op = _op  # for debugging: which operation made this Value
        # This node's own backward step. It reads `self.grad` (already final when it runs) and
        # ADDS the right share to each child's grad. A leaf has nothing to pass on, so it
        # starts as a function that does nothing.
        self._backward = lambda: None

    def __repr__(self) -> str:
        return f"Value(data={self.data}, grad={self.grad})"

    # ---- arithmetic: a plain int or float operand is wrapped in a Value ----

    def __add__(self, other: Value | float) -> Value:
        """self + other"""
        other = other if isinstance(other, Value) else Value(other)
        out = Value(self.data + other.data, (self, other), "+")

        def _backward() -> None:
            # d(a + b)/da = 1 and d(a + b)/db = 1: the gradient flows through unchanged.
            # "+=" and not "=": a Value used twice (x + x) must receive BOTH contributions.
            self.grad += out.grad
            other.grad += out.grad

        out._backward = _backward
        return out

    def __radd__(self, other: float) -> Value:
        """other + self, when other is a plain number: 1 + v"""
        return self + other  # addition is commutative, so reuse __add__

    def __mul__(self, other: Value | float) -> Value:
        """self * other"""
        other = other if isinstance(other, Value) else Value(other)
        out = Value(self.data * other.data, (self, other), "*")

        def _backward() -> None:
            # d(a * b)/da = b and d(a * b)/db = a, each times the gradient from above.
            self.grad += other.data * out.grad
            other.grad += self.data * out.grad

        out._backward = _backward
        return out

    def __rmul__(self, other: float) -> Value:
        """other * self: 2 * v"""
        return self * other

    def __neg__(self) -> Value:
        """-self"""
        return self * -1  # d(-a)/da = -1, which the multiplication rule already gives

    def __sub__(self, other: Value | float) -> Value:
        """self - other"""
        return self + (-other)  # built from + and negation, so it needs no backward of its own

    def __rsub__(self, other: float) -> Value:
        """other - self: 1 - v"""
        return other + (-self)

    def __truediv__(self, other: Value | float) -> Value:
        """self / other"""
        return self * other**-1  # a / b  ==  a * b**-1

    def __rtruediv__(self, other: float) -> Value:
        """other / self: 1 / v"""
        return other * self**-1

    def __pow__(self, exponent: float) -> Value:
        """self ** exponent. The exponent is a plain int or float, never a Value."""
        assert isinstance(exponent, int | float), "only int/float exponents are supported"
        out = Value(self.data**exponent, (self,), f"**{exponent}")

        def _backward() -> None:
            # Power rule: d(a ** n)/da = n * a ** (n - 1)
            self.grad += exponent * self.data ** (exponent - 1) * out.grad

        out._backward = _backward
        return out

    # ---- activation functions ----

    def relu(self) -> Value:
        """max(0, self). Gradient: 0 for negative inputs, 1 for positive ones."""
        out = Value(self.data if self.data > 0 else 0.0, (self,), "relu")

        def _backward() -> None:
            # Slope 1 where the input was positive, 0 otherwise. (At exactly 0 the slope is
            # undefined; we pick 0, as most libraries do.)
            self.grad += (1.0 if out.data > 0 else 0.0) * out.grad

        out._backward = _backward
        return out

    def tanh(self) -> Value:
        """Hyperbolic tangent of self."""
        t = math.tanh(self.data)
        out = Value(t, (self,), "tanh")

        def _backward() -> None:
            self.grad += (1 - t**2) * out.grad  # d tanh(a)/da = 1 - tanh(a)^2

        out._backward = _backward
        return out

    def exp(self) -> Value:
        """e ** self."""
        out = Value(math.exp(self.data), (self,), "exp")

        def _backward() -> None:
            self.grad += out.data * out.grad  # d e^a/da = e^a, which is out.data

        out._backward = _backward
        return out

    # ---- the point of it all ----

    def backward(self) -> None:
        """Set this Value's grad to 1.0 and fill in .grad on every Value it depends on.

        A Value used more than once gets the SUM of the gradients from each use.
        """
        # Step 1: order the graph so that every node comes AFTER all the nodes it was computed
        # from (a "topological order"). Walking it backwards then guarantees that when a node's
        # _backward runs, its own grad has already received every contribution from above.
        # This is a depth-first walk with an explicit stack, so a very long chain of operations
        # cannot hit Python's recursion limit.
        order: list[Value] = []
        seen: set[int] = set()
        stack: list[tuple[Value, bool]] = [(self, False)]
        while stack:
            node, children_done = stack.pop()
            if children_done:
                order.append(node)  # all of its children are already in `order`
            elif id(node) not in seen:
                seen.add(id(node))
                stack.append((node, True))  # come back to this node after its children
                for child in node._prev:
                    stack.append((child, False))

        # Step 2: the output's gradient with respect to itself is 1 (d out / d out = 1).
        self.grad = 1.0

        # Step 3: go from the output back to the inputs, applying each node's local rule.
        for node in reversed(order):
            node._backward()
