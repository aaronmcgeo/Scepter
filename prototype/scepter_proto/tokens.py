"""Token kinds and the Token type.

SKELETON: only the structural kinds from Phase 0's indent lexer are here (DQ-01 already decided:
spaces only). TODO(human): add each kind as its design question is decided (numbers, strings,
identifiers, keywords from DQ-06, operators from DQ-10, ...).
"""

from __future__ import annotations

from dataclasses import dataclass
from enum import Enum, auto

from .source import Span


class TokenKind(Enum):
    NEWLINE = auto()
    INDENT = auto()
    DEDENT = auto()
    EOF = auto()
    # TODO(human): the rest of the kinds


@dataclass(frozen=True)
class Token:
    kind: TokenKind
    text: str  # the exact source text ("" for INDENT, DEDENT and EOF)
    span: Span
