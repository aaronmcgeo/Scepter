"""The spec for Value: forward values, gradients, and a numerical gradient check."""

import random

import pytest
from micrograd.engine import Value

EPS = 1e-6  # step for the numerical derivative
TOL = 1e-4  # how close the analytic and numerical gradients must be


def numerical_grad(f, xs: list[float], i: int) -> float:
    """Central difference: (f(x + eps) - f(x - eps)) / 2eps, nudging only input i.

    This only runs the forward pass, so it is an independent check on backward().
    """
    up = list(xs)
    up[i] += EPS
    down = list(xs)
    down[i] -= EPS
    f_up = f(*[Value(x) for x in up]).data
    f_down = f(*[Value(x) for x in down]).data
    return (f_up - f_down) / (2 * EPS)


def assert_gradients_match(f, xs: list[float]) -> None:
    inputs = [Value(x) for x in xs]
    f(*inputs).backward()
    for i, v in enumerate(inputs):
        expected = numerical_grad(f, xs, i)
        assert v.grad == pytest.approx(expected, abs=TOL), f"input {i} at {xs}"


# ---- forward values ----


def test_forward_values_of_the_operators():
    a, b = Value(6.0), Value(3.0)
    assert (a + b).data == 9
    assert (a - b).data == 3
    assert (a * b).data == 18
    assert (a / b).data == 2
    assert (-a).data == -6
    assert (b**2).data == 9


def test_reversed_operators_work_with_plain_numbers():
    v = Value(4.0)
    assert (1 + v).data == 5
    assert (2 * v).data == 8
    assert (1 - v).data == -3
    assert (1 / v).data == 0.25


# ---- gradients by hand ----


def test_study_guide_hand_example():
    a, b, c, w = Value(3.0), Value(-2.0), Value(5.0), Value(4.0)
    L = (a * b + c) * w
    L.backward()
    assert L.data == -4
    assert (a.grad, b.grad, c.grad, w.grad) == (-8, 12, 4, -1)


def test_reused_node_accumulates_gradient():
    # y = x * x uses x twice, so dy/dx = x + x = 6. Overwriting with = instead of += gives 3.
    x = Value(3.0)
    y = x * x
    y.backward()
    assert x.grad == 6


def test_relu_gradient_is_zero_for_negative_input():
    v = Value(-2.0)
    out = v.relu()
    out.backward()
    assert out.data == 0
    assert v.grad == 0


def test_relu_gradient_is_one_for_positive_input():
    v = Value(3.0)
    out = v.relu()
    out.backward()
    assert out.data == 3
    assert v.grad == 1


def test_backward_on_a_fresh_graph_does_not_leak_into_another():
    a, b = Value(2.0), Value(5.0)
    (a * b).backward()
    c, d = Value(7.0), Value(-1.0)
    (c * d).backward()
    assert (c.grad, d.grad) == (-1, 7)  # only this graph's gradients
    assert (a.grad, b.grad) == (5, 2)  # the first graph is untouched


# ---- numerical gradient check, one operation at a time ----

# name -> (function, number of inputs, inputs must be positive)
OPS = {
    "add": (lambda a, b: a + b, 2, False),
    "sub": (lambda a, b: a - b, 2, False),
    "mul": (lambda a, b: a * b, 2, False),
    "div": (lambda a, b: a / b, 2, False),
    "neg": (lambda a: -a, 1, False),
    "pow_2": (lambda a: a**2, 1, False),
    "pow_3": (lambda a: a**3, 1, False),
    "pow_minus_1": (lambda a: a**-1, 1, False),
    "pow_half": (lambda a: a**0.5, 1, True),
    "radd": (lambda a: 1 + a, 1, False),
    "rmul": (lambda a: 2 * a, 1, False),
    "rsub": (lambda a: 1 - a, 1, False),
    "rtruediv": (lambda a: 1 / a, 1, False),
    "relu": (lambda a: a.relu(), 1, False),
    "tanh": (lambda a: a.tanh(), 1, False),
    "exp": (lambda a: a.exp(), 1, False),
}


@pytest.mark.parametrize("name", OPS)
def test_backward_matches_numerical_gradient(name):
    f, n_inputs, positive = OPS[name]
    rng = random.Random(1234)
    for _ in range(5):
        # Magnitudes in [0.5, 2] keep away from 0, where relu has a kink and 1/x blows up.
        signs = [1 if positive else rng.choice((-1, 1)) for _ in range(n_inputs)]
        xs = [sign * rng.uniform(0.5, 2.0) for sign in signs]
        assert_gradients_match(f, xs)


def composite(a, b, c):
    x = (a * b + c.exp()) / (1 + a**2) - b.tanh()
    y = x.relu() * (3 - c)
    return y + 2 * (c - a) ** 3 + 1 / (2 + c) - (-a)


def test_composite_expression_matches_numerical_gradient():
    assert_gradients_match(composite, [0.7, -1.3, 0.4])
