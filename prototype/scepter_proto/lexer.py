"""Lexer: source text to tokens. Aaron writes this.

Starting point: copy your own Phase 0 `learning/indent-lexer/indent_lexer.py` (once it passes its
12 tests) and extend it. Say in a comment that it started there. Claude does not write this logic.
"""

from __future__ import annotations

from .source import Source
from .tokens import Token


def lex(source: Source) -> list[Token]:
    """Turn `source` into tokens, ending with EOF.

    Report problems by raising CompileError([...]) with E01xx diagnostics.
    """
    raise NotImplementedError("TODO(human)")
