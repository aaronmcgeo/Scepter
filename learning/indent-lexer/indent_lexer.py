"""INDENT/DEDENT lexer (study guide Module 2.2).

Turns Python-style indentation into explicit tokens, the way Scepter's lexer will.
The tests in test_indent_lexer.py are the full spec. Read STUDY.md for a walk-through.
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
    tokens: list[Token] = []

    # THE KEY IDEA: a stack holding the width (in spaces) of every block that is open right now.
    # The bottom entry, 0, is the top level of the file; it is never popped.
    #   inside one block   -> [0, 4]
    #   inside two blocks  -> [0, 4, 8]
    open_widths = [0]

    # splitlines() gives no phantom empty last line, and it copes with CRLF files too.
    lines = src.splitlines()

    for number, raw in enumerate(lines, start=1):  # editors count lines from 1
        text = raw.strip()

        # 1. Blank, whitespace-only and comment-only lines produce no tokens and must NOT touch
        #    the stack. Skip them BEFORE measuring indentation: an 8-space comment inside a
        #    4-space block must not open a block.
        if text == "" or text.startswith("#"):
            continue

        # 2. Measure the indentation: the run of spaces and tabs before the first real character.
        indentation = raw[: len(raw) - len(raw.lstrip(" \t"))]
        if "\t" in indentation:
            raise IndentError("tabs are not allowed in indentation; use spaces", number)
        width = len(indentation)

        # 3. Compare with the innermost open block (the top of the stack).
        if width > open_widths[-1]:
            # Deeper: a block opens. One INDENT, however many spaces deeper the line is.
            open_widths.append(width)
            tokens.append(Token("INDENT", "", number))
        else:
            # Same or shallower. If the width is the same, the loop does nothing. If it is
            # shallower, close blocks, one DEDENT each, until the top is not deeper than this
            # line. Several blocks can close at once, which is why this is a `while`, not an `if`.
            while width < open_widths[-1]:
                open_widths.pop()
                tokens.append(Token("DEDENT", "", number))
            # After closing, the line must sit exactly on a block that is still open.
            # Example: stack [0, 8] and a line at width 4. Popping the 8 leaves 0, and 4 != 0,
            # so no open block has width 4: the indentation is invalid.
            if width != open_widths[-1]:
                raise IndentError("dedent does not match any open indentation level", number)

        # 4. The line itself: its stripped text, then the end of the line.
        tokens.append(Token("LINE", text, number))
        tokens.append(Token("NEWLINE", "", number))

    # 5. End of file: close every block still open. The 0 at the bottom is not a block, so stop
    #    when one entry is left. These tokens, and EOF, get the number of the line after the last.
    end_line = len(lines) + 1
    while len(open_widths) > 1:
        open_widths.pop()
        tokens.append(Token("DEDENT", "", end_line))
    tokens.append(Token("EOF", "", end_line))
    return tokens
