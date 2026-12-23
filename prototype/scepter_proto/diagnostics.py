"""Diagnostics: the error data type, the exceptions stages raise, and the pretty-printer.

Error code ranges: E01xx lexer, E02xx parser, E03xx names and scope, E04xx types, E05xx runtime.
The registry of codes lives in docs/syntax-spec-v0.md, appendix "Errors".

Contract for the stages (lexer, parser, checker): report problems by raising
`CompileError([...diagnostics])`. The parser may collect several before raising. The interpreter
raises `RuntimeFailure(diagnostic)` for the first runtime error.
"""

from __future__ import annotations

from dataclasses import dataclass

from .source import Source, Span


@dataclass(frozen=True)
class Diagnostic:
    code: str  # e.g. "E0201"
    title: str  # short headline, e.g. "mismatched types"
    span: Span
    label: str = ""  # text printed after the ^^^ underline
    help: str = ""  # optional one-line suggestion


class CompileError(Exception):
    """Lex, parse or type errors found in a program (exit code 65)."""

    def __init__(self, diagnostics: list[Diagnostic]) -> None:
        super().__init__(f"{len(diagnostics)} compile error(s)")
        self.diagnostics = diagnostics


class RuntimeFailure(Exception):
    """An error while the program runs (exit code 70)."""

    def __init__(self, diagnostic: Diagnostic) -> None:
        super().__init__(diagnostic.title)
        self.diagnostic = diagnostic


def render(diag: Diagnostic, source: Source) -> str:
    """Format one diagnostic like this (the gutter is as wide as the line number):

    error[E0201]: mismatched types
     --> examples/07_types.scep:4:13
      |
    4 |     total = "ten" + count
      |             ^^^^^ expected i64, found str
      |
      = help: convert with int("ten") or use a number
    """
    text = source.line_text(diag.span.line)
    number = str(diag.span.line)
    pad = " " * len(number)
    # Underline to the end of the first line at most; always at least one caret.
    width = max(1, min(diag.span.end - diag.span.start, len(text) - (diag.span.col - 1)))
    underline = " " * (diag.span.col - 1) + "^" * width
    if diag.label:
        underline += " " + diag.label

    lines = [
        f"error[{diag.code}]: {diag.title}",
        f"{pad}--> {source.name}:{diag.span.line}:{diag.span.col}",
        f"{pad} |",
        f"{number} | {text}",
        f"{pad} | {underline}",
    ]
    if diag.help:
        lines += [f"{pad} |", f"{pad} = help: {diag.help}"]
    return "\n".join(lines)
