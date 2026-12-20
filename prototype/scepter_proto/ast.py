"""AST node types.

SKELETON. TODO(human): add a node class for each construct as the grammar is decided. Every node
carries a Span so the checker and interpreter can point at the source.
"""

from __future__ import annotations

from dataclasses import dataclass, field

from .source import Span


@dataclass(frozen=True)
class Node:
    span: Span


@dataclass(frozen=True)
class Module(Node):
    """A whole source file."""

    body: list[Node] = field(default_factory=list)
