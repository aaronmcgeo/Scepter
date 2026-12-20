"""Parser: tokens to AST. Aaron writes this (Pratt parser for expressions)."""

from __future__ import annotations

from .ast import Module
from .source import Source
from .tokens import Token


def parse(tokens: list[Token], source: Source) -> Module:
    """Build the AST for a whole file.

    Report problems by raising CompileError([...]) with E02xx diagnostics. The goal is to recover
    after an error and report several per file.
    """
    raise NotImplementedError("TODO(human)")
