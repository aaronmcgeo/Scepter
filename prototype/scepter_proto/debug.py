"""Pretty-printers for `tokens` and `ast`. They work for any token kind or AST node, so they need
no change when a new one is added."""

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


def _shown_fields(node: object):
    """The fields worth printing: not spans, and not fields marked hidden (like `ty`)."""
    for f in fields(node):  # type: ignore[arg-type]
        value = getattr(node, f.name)
        if isinstance(value, Span) or f.metadata.get("hide"):
            continue
        yield f.name, value


def _is_node(value: object) -> bool:
    return is_dataclass(value) and not isinstance(value, type)


def dump_ast(node: object, indent: int = 0) -> str:
    """The tree as indented text: node name, then one line per field. Spans are left out."""
    pad = "  " * indent
    if isinstance(node, list):
        if not node:
            return f"{pad}[]"
        return "\n".join(dump_ast(item, indent) for item in node)
    if not _is_node(node):
        return f"{pad}{node!r}"

    lines = [f"{pad}{type(node).__name__}"]
    for name, value in _shown_fields(node):
        if isinstance(value, list) or _is_node(value):
            lines.append(f"{pad}  {name}:")
            lines.append(dump_ast(value, indent + 2))
        else:
            lines.append(f"{pad}  {name}: {value!r}")
    return "\n".join(lines)


def sexp(node: object) -> str:
    """The tree on one line, like a Lisp expression: `(Binary + (IntLit 1) (IntLit 2))`.

    Compact and span-free, so tests can compare the shape of a tree with a short string.
    Names, operators and strings print as plain words or quoted text; None prints as `_`.
    """
    if isinstance(node, list):
        return "[" + " ".join(sexp(item) for item in node) + "]"
    if not _is_node(node):
        if node is None:
            return "_"
        if isinstance(node, str):
            plain = node != "" and not any(c in node for c in " ()[]\"'\n")
            return node if plain else repr(node)
        return repr(node)
    # Empty strings (a missing number suffix, say) are left out to keep the output short.
    parts = [type(node).__name__] + [sexp(v) for _, v in _shown_fields(node) if v != ""]
    return "(" + " ".join(parts) + ")"
