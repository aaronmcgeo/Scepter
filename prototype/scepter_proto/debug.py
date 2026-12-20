"""Pretty-printers for `tokens` and `ast`. They work for any token kind or AST node, so they need
no change when Aaron adds new ones."""

from __future__ import annotations

from dataclasses import fields, is_dataclass

from .source import Span
from .tokens import Token


def dump_tokens(tokens: list[Token]) -> str:
    """One token per line: `line:col  KIND  'text'`."""
    rows = []
    for t in tokens:
        text = repr(t.text) if t.text else ""
        rows.append(f"{t.span.line}:{t.span.col:<4} {t.kind.name:<10} {text}".rstrip())
    return "\n".join(rows)


def dump_ast(node: object, indent: int = 0) -> str:
    """The tree as indented text: node name, then one line per field. Spans are left out."""
    pad = "  " * indent
    if isinstance(node, list):
        if not node:
            return f"{pad}[]"
        return "\n".join(dump_ast(item, indent) for item in node)
    if not is_dataclass(node) or isinstance(node, type):
        return f"{pad}{node!r}"

    lines = [f"{pad}{type(node).__name__}"]
    for f in fields(node):
        value = getattr(node, f.name)
        if isinstance(value, Span):
            continue
        if isinstance(value, list) or (is_dataclass(value) and not isinstance(value, type)):
            lines.append(f"{pad}  {f.name}:")
            lines.append(dump_ast(value, indent + 2))
        else:
            lines.append(f"{pad}  {f.name}: {value!r}")
    return "\n".join(lines)
