"""Calculator: lexer, parser, AST and evaluator (study guide Module 2.9).

Precedence, lowest to highest (Python semantics):
  1. assignment   x = expr       the right side is a full expression
  2. + -          left-associative
  3. * / %        left-associative
  4. unary -      -x, --x
  5. **           right-associative; binds tighter than a unary minus on its LEFT
                  (-2 ** 2 == -4), but its right side may start with one (2 ** -1 == 0.5)
  6. atoms        numbers, names, ( expr )

The tests in test_calculator.py are the full spec.
"""

from __future__ import annotations

from dataclasses import dataclass

# ---- tokens ----


@dataclass(frozen=True)
class Token:
    kind: str  # "NUM", "NAME", "OP" or "EOF"
    text: str  # the source text, e.g. "3.5", "x", "**", "("; "" for EOF


# ---- errors ----


class CalcError(Exception):
    """Base class for every calculator error."""


class LexError(CalcError):
    """A character that can't start a token, like "$"."""


class ParseError(CalcError):
    """Tokens that don't fit the grammar, like "2 3" or "(1 + 2"."""


class NameError_(CalcError):  # trailing "_" so it doesn't shadow Python's built-in NameError
    """A variable used before it was assigned."""


# ---- AST ----


@dataclass(frozen=True)
class Num:
    value: float


@dataclass(frozen=True)
class Var:
    name: str


@dataclass(frozen=True)
class Unary:
    op: str  # "-"
    operand: Node


@dataclass(frozen=True)
class Binary:
    op: str  # "+", "-", "*", "/", "%" or "**"
    left: Node
    right: Node


@dataclass(frozen=True)
class Assign:
    name: str
    value: Node


Node = Num | Var | Unary | Binary | Assign


# ---- the parts you write ----


def tokenize(src: str) -> list[Token]:
    """Turn source text into tokens, ending with exactly one EOF token.

    NUM: digits with an optional fractional part ("2", "3.25"). NAME: a letter or "_", then
    letters, digits or "_". OP: one of  + - * / % ** = ( ). Spaces are skipped.
    Any other character raises LexError.
    """
    raise NotImplementedError("TODO(human)")


def parse(tokens: list[Token]) -> Node:
    """Build the AST for exactly one statement: an assignment or an expression.

    Raises ParseError for a missing token, an unexpected token, or tokens left before EOF.
    """
    raise NotImplementedError("TODO(human)")


def evaluate(node: Node, env: dict[str, float]) -> float:
    """Compute the value of `node`. Assign stores the value in `env` and returns it.

    Raises NameError_ for an unknown variable and CalcError("division by zero") for x / 0.
    """
    raise NotImplementedError("TODO(human)")


def run(src: str, env: dict[str, float]) -> float:
    """tokenize, then parse, then evaluate."""
    raise NotImplementedError("TODO(human)")
