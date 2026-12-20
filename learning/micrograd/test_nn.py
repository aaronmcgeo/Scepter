"""The spec for the neural network classes, including a real training run."""

import random

from micrograd.engine import Value
from micrograd.nn import MLP, Layer, Neuron


def test_neuron_has_one_weight_per_input_plus_a_bias():
    random.seed(0)
    assert len(Neuron(3).parameters()) == 4


def test_layer_with_one_neuron_returns_a_single_value():
    random.seed(0)
    assert isinstance(Layer(2, 1)([1.0, 2.0]), Value)


def test_layer_with_several_neurons_returns_a_list():
    random.seed(0)
    out = Layer(2, 3)([1.0, 2.0])
    assert isinstance(out, list) and len(out) == 3


def test_mlp_parameter_count():
    # (3 + 1) * 4  +  (4 + 1) * 4  +  (4 + 1) * 1  =  16 + 20 + 5  =  41
    random.seed(0)
    assert len(MLP(3, [4, 4, 1]).parameters()) == 41


def test_mlp_learns_a_line_with_gradient_descent():
    # Fit y = 2x + 1 with a single linear neuron, using plain gradient descent on MSE.
    random.seed(42)
    xs = [-1.0 + 0.25 * i for i in range(8)]
    ys = [2 * x + 1 for x in xs]
    model = MLP(1, [1])
    learning_rate = 0.1

    for _ in range(500):
        preds = [model([x]) for x in xs]
        loss = sum((p - y) ** 2 for p, y in zip(preds, ys, strict=True)) * (1 / len(xs))
        for p in model.parameters():
            p.grad = 0.0  # reset, or gradients from earlier steps pile up
        loss.backward()
        for p in model.parameters():
            p.data -= learning_rate * p.grad
        if loss.data < 1e-3:
            break

    assert loss.data < 1e-3
