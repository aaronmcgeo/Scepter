"""The spec for the Python calculator."""

import pytest
from calculator import (
    Assign,
    Binary,
    CalcError,
    LexError,
    NameError_,
    Num,
    ParseError,
    Token,
    Unary,
    Var,
    parse,
    run,
    tokenize,
)

# ---- values: input -> expected result ----

CASES = [
    ("1 + 2", 3),
    ("2 + 3 * 4", 14),  # * binds tighter than +
    ("(2 + 3) * 4", 20),  # parentheses override precedence
    ("10 - 4 - 3", 3),  # left-associative: (10 - 4) - 3
    ("10 / 4", 2.5),  # true division
    ("10 % 4", 2),
    ("-3 + 5", 2),
    ("--4", 4),
    ("2 ** 3 ** 2", 512),  # right-associative: 2 ** (3 ** 2)
    ("-2 ** 2", -4),  # -(2 ** 2)
    ("2 ** -1", 0.5),
    ("(2 + 3) * -4 + 10 / 4", -17.5),
]


@pytest.mark.parametrize(("src", "expected"), CASES, ids=[src for src, _ in CASES])
def test_evaluates(src, expected):
    assert run(src, {}) == expected


# ---- variables ----


def test_assignment_returns_the_value_and_stores_it():
    env = {}
    assert run("x = 5", env) == 5
    assert run("x * 2", env) == 10
    assert env == {"x": 5}


def test_undefined_variable_raises_name_error():
    with pytest.raises(NameError_):
        run("y + 1", {})


# ---- errors ----


def test_leftover_tokens_raise_parse_error():
    with pytest.raises(ParseError):
        run("2 3", {})


def test_missing_close_paren_raises_parse_error():
    with pytest.raises(ParseError):
        run("(1 + 2", {})


def test_division_by_zero_raises_calc_error():
    with pytest.raises(CalcError, match="division by zero"):
        run("1 / 0", {})


def test_unknown_character_raises_lex_error():
    with pytest.raises(LexError):
        run("2 $ 3", {})


# ---- structure: precedence lives in the shape of the tree ----


def test_tokenize_splits_names_operators_and_numbers():
    assert tokenize("x = 2 ** 3.5") == [
        Token("NAME", "x"),
        Token("OP", "="),
        Token("NUM", "2"),
        Token("OP", "**"),
        Token("NUM", "3.5"),
        Token("EOF", ""),
    ]


def test_multiplication_is_a_child_of_addition():
    # 2 + 3 * 4  ==  2 + (3 * 4)
    assert parse(tokenize("2 + 3 * 4")) == Binary("+", Num(2), Binary("*", Num(3), Num(4)))


def test_unary_minus_wraps_the_power():
    # -x ** 2  ==  -(x ** 2)
    assert parse(tokenize("-x ** 2")) == Unary("-", Binary("**", Var("x"), Num(2)))


def test_assignment_holds_the_whole_expression():
    assert parse(tokenize("x = 1 + 2")) == Assign("x", Binary("+", Num(1), Num(2)))
