"""Modules (DQ-36): load every file a program imports and merge them into one Module.

A file is a module. `import geometry.shapes` loads `geometry/shapes.scep` next to the main file;
`std.math` comes from the standard library folder. Every top-level name of an imported module is
renamed to its qualified form (`geometry.shapes.area`), and every reference to it is rewritten, so
the checker and the interpreter see one ordinary program whose names happen to contain dots.

Spans: each file is lexed on its own and its offsets are then shifted by a base, so one number line
covers every file; a SourceMap turns an offset back into its file for error messages.
"""

from __future__ import annotations

import os
import sys
from dataclasses import fields, is_dataclass
from pathlib import Path

from . import ast
from .diagnostics import CompileError, Diagnostic
from .lexer import lex
from .parser import parse
from .source import Source, Span
from .tokens import Token

STDLIB = Path(os.environ.get("SCEPTER_STDLIB", Path(__file__).resolve().parents[2] / "stdlib"))


class SourceMap:
    """The files of a program, each at its own base offset."""

    def __init__(self) -> None:
        self.files: list[tuple[int, Source]] = []
        self.next_base = 0

    def add(self, source: Source) -> int:
        base = self.next_base
        self.files.append((base, source))
        self.next_base = base + len(source.text) + 1
        return base

    def for_span(self, span: Span) -> Source:
        found = self.files[0][1]
        for base, source in self.files:
            if base <= span.start:
                found = source
        return found


def shift(span: Span, base: int) -> Span:
    return Span(span.line, span.col, span.start + base, span.end + base)


def parse_file(source: Source, base: int) -> ast.Module:
    """Lex and parse one file, with every span moved by `base`."""
    try:
        tokens = [
            Token(t.kind, t.text, shift(t.span, base), t.value, t.suffix) for t in lex(source)
        ]
    except CompileError as err:
        raise CompileError(
            [
                Diagnostic(d.code, d.title, shift(d.span, base), d.label, d.help)
                for d in err.diagnostics
            ]
        ) from None
    return parse(tokens, source)


def module_file(path: list[str], main_dir: Path) -> tuple[Path, str]:
    """Where module `path` lives, and the name shown in messages."""
    rel = "/".join(path) + ".scep"
    if path[0] == "std":
        return STDLIB / rel, rel
    full = main_dir / rel
    return full, full.as_posix()


def warn_old_extension(name: str) -> None:
    """`.sct` is the extension of v0.4; it works until v0.6 (DQ-67)."""
    if name.endswith(".sct"):
        print(
            "warning[E0309]: the file extension `.sct` is out of date\n"
            f" --> {name}\n"
            f"  = help: rename the file to `{name.removesuffix('.sct')}.scep`; "
            "Scepter 0.6 will no longer accept `.sct`\n",
            file=sys.stderr,
        )


def defined_names(module: ast.Module) -> set[str]:
    return {
        item.name
        for item in module.items
        if isinstance(item, ast.FuncDef | ast.StructDef | ast.EnumDef | ast.ConstDef)
    }


def load_program(main: Source, smap: SourceMap | None = None) -> tuple[ast.Module, SourceMap]:
    """The main file and everything it imports, merged into one Module. `smap` may already hold the
    main file (at base 0); the imported files are added to it."""
    if smap is None:
        smap = SourceMap()
        smap.add(main)
    main_module = parse_file(main, 0)
    if not any(isinstance(i, ast.Import) for i in main_module.items):
        return main_module, smap  # the common case: one file, nothing to do

    main_dir = Path(main.name).parent
    loaded: dict[str, ast.Module] = {}
    order: list[str] = []  # dependencies before the modules that import them

    def load_imports(module: ast.Module, chain: list[str]) -> None:
        for imp in module.items:
            if not isinstance(imp, ast.Import):
                continue
            name = ".".join(imp.path)
            if name in chain:
                cycle = " -> ".join([*chain[chain.index(name) :], name])
                raise CompileError(
                    [
                        Diagnostic(
                            "E0307",
                            "import cycle",
                            imp.span,
                            cycle,
                            "move shared code into a third module",
                        )
                    ]
                )
            if name in loaded:
                continue
            path, shown = module_file(imp.path, main_dir)
            old = path.with_suffix(".sct")
            if imp.path[0] != "std" and not path.is_file() and old.is_file():
                path, shown = old, old.as_posix()
                warn_old_extension(shown)
            try:
                text = path.read_text(encoding="utf-8")
            except OSError:
                raise CompileError(
                    [
                        Diagnostic(
                            "E0306",
                            f"module `{name}` not found",
                            imp.span,
                            f"there is no file {shown}",
                        )
                    ]
                ) from None
            source = Source(shown, text.replace("\r\n", "\n"))
            sub = parse_file(source, smap.add(source))
            loaded[name] = sub
            load_imports(sub, [*chain, name])
            order.append(name)

    load_imports(main_module, [""])

    # Each module's own names, taken before any renaming.
    exports = {name: defined_names(m) for name, m in loaded.items()}
    items: list[ast.Node] = []
    for name in order:
        items += Qualifier(loaded[name], name, exports).run()
    items += Qualifier(main_module, "", exports).run()
    return ast.Module(main_module.span, items), smap


class Qualifier:
    """Rename one module's definitions to their qualified names and rewrite its references."""

    def __init__(self, module: ast.Module, name: str, exports: dict[str, set[str]]) -> None:
        self.module = module
        self.prefix = f"{name}." if name else ""
        self.exports = exports
        self.env: dict[str, str] = {d: self.prefix + d for d in defined_names(module)}
        self.modules: set[str] = set()  # modules imported with `import a.b`
        self.locals: set[str] = set()

    def run(self) -> list[ast.Node]:
        for imp in self.module.items:
            if not isinstance(imp, ast.Import):
                continue
            target = ".".join(imp.path)
            if imp.names is None:
                self.modules.add(target)
                continue
            available = self.exports[target]
            for n in imp.names:
                if n not in available:
                    raise CompileError(
                        [
                            Diagnostic(
                                "E0308",
                                f"`{n}` is not defined in module `{target}`",
                                imp.span,
                                "not found",
                            )
                        ]
                    )
                self.env[n] = f"{target}.{n}"
        items = [i for i in self.module.items if not isinstance(i, ast.Import)]
        for item in items:
            if isinstance(item, ast.FuncDef):
                self.function(item)
                item.name = self.prefix + item.name
            elif isinstance(item, ast.StructDef):
                for f in item.fields:
                    self.locals = set()
                    self.walk(f)
                for m in item.methods:
                    self.function(m)
                item.name = self.prefix + item.name
            elif isinstance(item, ast.EnumDef):
                self.walk(item)
                item.name = self.prefix + item.name
            elif isinstance(item, ast.ConstDef):
                self.locals = set()
                self.walk(item)
                item.name = self.prefix + item.name
        return items

    def function(self, fn: ast.FuncDef) -> None:
        self.locals = {p.name for p in fn.params}
        self.collect_locals(fn.body)
        self.walk(fn)

    def collect_locals(self, node: object) -> None:
        """Every name a function body binds (Python's rule: assigned anywhere means local)."""
        if isinstance(node, list):
            for x in node:
                self.collect_locals(x)
            return
        if isinstance(node, ast.Assign) and isinstance(node.target, ast.Name):
            self.locals.add(node.target.id)
        elif isinstance(node, ast.For):
            self.locals.add(node.var)
        elif isinstance(node, ast.NamePat):
            self.locals.add(node.name)
        elif isinstance(node, ast.VariantPat):
            self.locals.update(b for b in node.bindings if b is not None)
        if is_dataclass(node) and not isinstance(node, type):
            for f in fields(node):
                self.collect_locals(getattr(node, f.name))

    # ---- rewriting ----

    def walk(self, node: object) -> None:
        """Rewrite every expression, type and pattern inside `node`, in place."""
        for f in fields(node):  # type: ignore[arg-type]
            value = getattr(node, f.name)
            if isinstance(value, ast.Expr):
                setattr(node, f.name, self.expr(value))
            elif isinstance(value, list):
                setattr(
                    node,
                    f.name,
                    [self.expr(v) if isinstance(v, ast.Expr) else self.other(v) for v in value],
                )
            elif is_dataclass(value) and not isinstance(value, type):
                self.other(value)

    def other(self, node: object) -> object:
        if isinstance(node, ast.TypeRef):
            node.name = self.type_name(node)
        if isinstance(node, ast.VariantPat) and node.enum is not None:
            node.enum = self.env.get(node.enum, node.enum)
        if is_dataclass(node) and not isinstance(node, type):
            self.walk(node)
        return node

    def type_name(self, ref: ast.TypeRef) -> str:
        if "." in ref.name:
            mod, _, member = ref.name.rpartition(".")
            if mod in self.modules:
                self.check_member(mod, member, ref.span)
            return ref.name
        return self.env.get(ref.name, ref.name)

    def check_member(self, mod: str, member: str, span: Span) -> None:
        if member not in self.exports[mod]:
            raise CompileError(
                [
                    Diagnostic(
                        "E0308", f"`{member}` is not defined in module `{mod}`", span, "not found"
                    )
                ]
            )

    def dotted(self, e: ast.Expr) -> str | None:
        if isinstance(e, ast.Name):
            return None if e.id in self.locals else e.id
        if isinstance(e, ast.Attribute):
            inner = self.dotted(e.obj)
            return None if inner is None else f"{inner}.{e.name}"
        return None

    def expr(self, e: ast.Expr) -> ast.Expr:
        if isinstance(e, ast.Name):
            if e.id not in self.locals and e.id in self.env:
                return ast.Name(e.span, self.env[e.id])
            return e
        if isinstance(e, ast.Attribute):
            chain = self.dotted(e.obj)
            if chain is not None and chain in self.modules:
                self.check_member(chain, e.name, e.name_span)
                return ast.Name(e.span, f"{chain}.{e.name}")
        self.walk(e)
        return e
