"""Source files and spans (positions in them). Used by every stage and by the diagnostics."""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Span:
    """A region of source text. `line` and `col` are 1-based; `start`/`end` are character offsets
    into the whole file (`end` is exclusive) and are what the stages should carry around."""

    line: int
    col: int
    start: int
    end: int


class Source:
    """One source file: its name (as shown in error messages) and its text."""

    def __init__(self, name: str, text: str) -> None:
        self.name = name
        self.text = text
        self._lines = text.split("\n")

    def line_text(self, line: int) -> str:
        """The text of 1-based `line`, without its newline ("" if out of range)."""
        if 1 <= line <= len(self._lines):
            return self._lines[line - 1].rstrip("\r")
        return ""

    def span(self, start: int, end: int) -> Span:
        """Build a Span from two offsets, working out the line and column of `start`."""
        line = self.text.count("\n", 0, start) + 1
        col = start - (self.text.rfind("\n", 0, start) + 1) + 1
        return Span(line, col, start, end)
