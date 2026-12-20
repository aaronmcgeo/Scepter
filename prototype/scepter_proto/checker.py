"""Type checker.

PLACEHOLDER until milestone M5: it accepts every program, so that milestones M3 and M4 can run
the interpreter on examples. M5 replaces this file with the real checker.
"""

from __future__ import annotations

from .ast import Module
from .source import Source


def check(module: Module, source: Source) -> None:
    """Check names, scopes and types. Raises CompileError with E03xx and E04xx diagnostics."""
    return None
