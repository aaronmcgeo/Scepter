"""Calculator: lexer, parser, AST and evaluator (study guide Module 2.9).

Precedence, lowest to highest (Python semantics):
  1. assignment   x = expr       the right side is a full expression
  2. + -          left-associative
  3. * / %        left-associative
  4. unary -      -x, --x
  5. **           right-associative; binds tighter than a unary minus on its LEFT
                  (-2 ** 2 == -4), but its right side may start with one (2 ** -1 == 0.5)
  6. atoms        numbers, names, ( expr )

The tests in test_calculator.py are the full spec. Read STUDY.md for a walk-through.

The pipeline has three stages, each a separate function:

    "2 + 3 * 4"  --tokenize-->  [NUM 2, OP +, NUM 3, OP *, NUM 4, EOF]
                 --parse------>  Binary("+", Num(2), Binary("*", Num(3), Num(4)))
                 --evaluate--->  14.0

Precedence is not stored anywhere as a number. It lives in the SHAPE of the tree: the
multiplication is a child of the addition, so it is computed first.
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


# ---- stage 1: the lexer ----

# Operators made of ONE character. "**" is checked first because it starts with "*".
SINGLE_CHAR_OPS = "+-*/%=()"
DIGITS = "0123456789"


def tokenize(src: str) -> list[Token]:
    """Turn source text into tokens, ending with exactly one EOF token.

    NUM: digits with an optional fractional part ("2", "3.25"). NAME: a letter or "_", then
    letters, digits or "_". OP: one of  + - * / % ** = ( ). Spaces are skipped.
    Any other character raises LexError.
    """
    tokens: list[Token] = []
    i = 0  # index of the character we are looking at
    while i < len(src):
        ch = src[i]

        if ch.isspace():
            i += 1  # spaces only separate tokens; they are not tokens themselves

        elif ch in DIGITS:  # not ch.isdigit(): that also accepts "²", which float() rejects
            start = i
            while i < len(src) and src[i] in DIGITS:
                i += 1
            # A "." belongs to the number only if a digit follows it ("3.25", not "3.").
            if i + 1 < len(src) and src[i] == "." and src[i + 1] in DIGITS:
                i += 1  # the "."
                while i < len(src) and src[i] in DIGITS:
                    i += 1
            tokens.append(Token("NUM", src[start:i]))

        elif ch.isalpha() or ch == "_":
            start = i
            while i < len(src) and (src[i].isalnum() or src[i] == "_"):
                i += 1
            tokens.append(Token("NAME", src[start:i]))

        elif src.startswith("**", i):  # look for the two-character operator first
            tokens.append(Token("OP", "**"))
            i += 2

        elif ch in SINGLE_CHAR_OPS:
            tokens.append(Token("OP", ch))
            i += 1

        else:
            raise LexError(f"unexpected character {ch!r} at position {i}")

    tokens.append(Token("EOF", ""))
    return tokens


# ---- stage 2: the parser (recursive descent) ----
#
# Grammar. One function below per rule; a rule calls the rule of the next HIGHER precedence.
#
#   statement  = NAME "=" expression | expression
#   expression = term   (("+" | "-") term)*
#   term       = unary  (("*" | "/" | "%") unary)*
#   unary      = "-" unary | power
#   power      = atom ["**" unary]
#   atom       = NUM | NAME | "(" expression ")"
#
# `(...)*` means "zero or more times" and becomes a while loop. The loop is what makes
# + - * / % LEFT-associative: 10 - 4 - 3 is built as (10 - 4) - 3.
# `power` calls `unary` for its right side, which is what makes ** RIGHT-associative
# (2 ** 3 ** 2 is 2 ** (3 ** 2)) and lets the exponent be negative (2 ** -1).


class _Parser:
    """Holds the token list and our position in it. One method per grammar rule."""

    def __init__(self, tokens: list[Token]) -> None:
        self.tokens = tokens
        self.pos = 0

    # -- helpers --

    def peek(self) -> Token:
        """The current token. The list always ends with EOF and we never move past it."""
        return self.tokens[self.pos]

    def advance(self) -> Token:
        token = self.tokens[self.pos]
        if token.kind != "EOF":
            self.pos += 1
        return token

    def at_op(self, *ops: str) -> bool:
        token = self.peek()
        return token.kind == "OP" and token.text in ops

    def expect_op(self, op: str) -> None:
        if not self.at_op(op):
            raise ParseError(f"expected {op!r}, found {self.describe(self.peek())}")
        self.advance()

    @staticmethod
    def describe(token: Token) -> str:
        return "end of input" if token.kind == "EOF" else repr(token.text)

    # -- grammar rules --

    def statement(self) -> Node:
        # An assignment starts with NAME then "=". One token of look-ahead isn't enough to
        # tell it from the expression `x`, so we look at the token after it as well.
        nxt = self.tokens[self.pos + 1] if self.pos + 1 < len(self.tokens) else None
        if self.peek().kind == "NAME" and nxt is not None and nxt.kind == "OP" and nxt.text == "=":
            name = self.advance().text
            self.advance()  # the "="
            node: Node = Assign(name, self.expression())
        else:
            node = self.expression()
        if self.peek().kind != "EOF":  # leftover tokens, like the "3" in "2 3"
            raise ParseError(f"unexpected {self.describe(self.peek())}")
        return node

    def expression(self) -> Node:
        node = self.term()
        while self.at_op("+", "-"):
            op = self.advance().text
            # Build the tree upwards: the old tree becomes the LEFT child. That is left-assoc.
            node = Binary(op, node, self.term())
        return node

    def term(self) -> Node:
        node = self.unary()
        while self.at_op("*", "/", "%"):
            op = self.advance().text
            node = Binary(op, node, self.unary())
        return node

    def unary(self) -> Node:
        if self.at_op("-"):
            self.advance()
            return Unary("-", self.unary())  # recursion allows "--4"
        return self.power()

    def power(self) -> Node:
        base = self.atom()
        if self.at_op("**"):
            self.advance()
            # Right side is a whole `unary`, not an `atom`: that gives right-associativity
            # and allows a minus sign in the exponent.
            return Binary("**", base, self.unary())
        return base

    def atom(self) -> Node:
        token = self.peek()
        if token.kind == "NUM":
            self.advance()
            return Num(float(token.text))
        if token.kind == "NAME":
            self.advance()
            return Var(token.text)
        if self.at_op("("):
            self.advance()
            inner = self.expression()
            self.expect_op(")")  # a missing ")" is reported here
            return inner
        raise ParseError(f"expected a number, a name or '(', found {self.describe(token)}")


def parse(tokens: list[Token]) -> Node:
    """Build the AST for exactly one statement: an assignment or an expression.

    Raises ParseError for a missing token, an unexpected token, or tokens left before EOF.
    """
    return _Parser(tokens).statement()


# ---- stage 3: the evaluator ----


def evaluate(node: Node, env: dict[str, float]) -> float:
    """Compute the value of `node`. Assign stores the value in `env` and returns it.

    Raises NameError_ for an unknown variable and CalcError("division by zero") for x / 0.
    """
    # A tree is evaluated bottom-up: to know the value of a node, first evaluate its children.
    if isinstance(node, Num):
        return node.value

    if isinstance(node, Var):
        if node.name not in env:
            raise NameError_(f"undefined variable {node.name!r}")
        return env[node.name]

    if isinstance(node, Assign):
        value = evaluate(node.value, env)
        env[node.name] = value
        return value

    if isinstance(node, Unary):
        return -evaluate(node.operand, env)

    # What is left is Binary. Evaluate both sides, then apply the operator.
    left = evaluate(node.left, env)
    right = evaluate(node.right, env)
    try:
        if node.op == "+":
            result = left + right
        elif node.op == "-":
            result = left - right
        elif node.op == "*":
            result = left * right
        elif node.op == "/":
            result = left / right
        elif node.op == "%":
            result = left % right
        else:  # "**"
            result = left**right
    except ZeroDivisionError:  # 1 / 0, 1 % 0 and 0 ** -1 all end up here
        raise CalcError("division by zero") from None
    except OverflowError:  # for example 10 ** 1000 as a float
        raise CalcError("result is too large") from None
    if isinstance(result, complex):  # (-8) ** 0.5 gives a complex number in Python
        raise CalcError("result is not a real number")
    return result


def run(src: str, env: dict[str, float]) -> float:
    """tokenize, then parse, then evaluate."""
    return evaluate(parse(tokenize(src)), env)
