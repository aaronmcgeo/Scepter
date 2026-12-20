"""Type checker. Aaron writes this."""

from __future__ import annotations

from .ast import Module
from .source import Source


def check(module: Module, source: Source) -> None:
    """Check names, scopes and types.

    Report problems by raising CompileError([...]) with E03xx (names) and E04xx (types)
    diagnostics. Return normally if the program is fine.
    """
    raise NotImplementedError("TODO(human)")
