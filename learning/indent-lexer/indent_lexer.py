"""INDENT/DEDENT lexer (study guide Module 2.2).

Turns Python-style indentation into explicit tokens, the way Scepter's lexer will.
The tests in test_indent_lexer.py are the full spec.
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Token:
    kind: str  # "LINE", "NEWLINE", "INDENT", "DEDENT" or "EOF"
    value: str  # the stripped line text for LINE; "" for every other kind
    line: int  # 1-based source line number


class IndentError(Exception):
    """Bad indentation. `line` is the 1-based line where it was found."""

    def __init__(self, message: str, line: int) -> None:
        super().__init__(f"line {line}: {message}")
        self.line = line


def lex(src: str) -> list[Token]:
    """Split `src` into tokens.

    - Indentation is counted in spaces. A tab in the indentation of a non-blank line raises
      IndentError for that line (Scepter allows spaces only).
    - Blank lines, whitespace-only lines and whole-line comments (first non-space char is "#")
      produce no tokens and never change the indentation level.
    - Every other line produces, in order: INDENT if it is more indented than the current block,
      or one DEDENT per block it closes if it is less indented; then LINE (the stripped text);
      then NEWLINE. Dedenting to a width that no open block uses raises IndentError.
    - At the end of the input: one DEDENT per block still open, then EOF.
    - INDENT, DEDENT, LINE and NEWLINE carry the number of the line that caused them. The final
      DEDENTs and EOF carry the number one past the last line: len(src.splitlines()) + 1.
    """
    raise NotImplementedError("TODO(human)")
