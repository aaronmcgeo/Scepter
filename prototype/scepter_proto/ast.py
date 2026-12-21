"""AST node types: the tree the parser builds and the checker and interpreter walk.

Every node carries a `span` so that errors can point at the source. Expression nodes also have a
`ty` slot: the parser leaves it empty and the type checker (M5) fills it in with the node's type, so
the interpreter can see, for example, that `1` was used as an `f64`.

The node classes mirror the grammar in docs/syntax-spec-v0.md one to one: one class per rule that
needs one. Each class is a plain dataclass; there is no behaviour here.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

from .source import Span


@dataclass(eq=False)
class Node:
    span: Span


# ---- types written in the source ----


@dataclass(eq=False)
class TypeRef(Node):
    """A type as written: `i64`, `list[i64]`, `Tensor[f32, B, 784]`, `None`."""

    name: str
    args: list[TypeRef | IntDim] = field(default_factory=list)


@dataclass(eq=False)
class IntDim(Node):
    """An integer used as a type argument, such as the `784` in `Tensor[f32, 784]`."""

    value: int


# ---- expressions ----


@dataclass(eq=False)
class Expr(Node):
    # Filled in by the type checker. Hidden from the AST dumps and reprs.
    ty: Any = field(default=None, init=False, repr=False, compare=False, metadata={"hide": True})


@dataclass(eq=False)
class IntLit(Expr):
    value: int
    suffix: str = ""


@dataclass(eq=False)
class FloatLit(Expr):
    value: float
    suffix: str = ""


@dataclass(eq=False)
class StrLit(Expr):
    value: str


@dataclass(eq=False)
class BoolLit(Expr):
    value: bool


@dataclass(eq=False)
class NoneLit(Expr):
    pass


@dataclass(eq=False)
class Name(Expr):
    id: str


@dataclass(eq=False)
class ListLit(Expr):
    items: list[Expr]


@dataclass(eq=False)
class Unary(Expr):
    op: str  # "-", "~" or "not"
    operand: Expr


@dataclass(eq=False)
class Binary(Expr):
    # Arithmetic, bitwise, comparison, "@", and the short-circuit "and" / "or".
    op: str
    left: Expr
    right: Expr


@dataclass(eq=False)
class Ternary(Expr):
    """`then if cond else otherwise`"""

    cond: Expr
    then: Expr
    otherwise: Expr


@dataclass(eq=False)
class Arg(Node):
    """One argument of a call. `name` is set for `Point(x=1.0)`."""

    name: str | None
    value: Expr


@dataclass(eq=False)
class Call(Expr):
    func: Expr
    args: list[Arg]


@dataclass(eq=False)
class Index(Expr):
    obj: Expr
    index: Expr


@dataclass(eq=False)
class Attribute(Expr):
    """Field access or method name: `p.x`."""

    obj: Expr
    name: str
    name_span: Span


# ---- patterns (in `match`) ----


@dataclass(eq=False)
class Pattern(Node):
    pass


@dataclass(eq=False)
class WildcardPat(Pattern):
    """`_`"""


@dataclass(eq=False)
class LiteralPat(Pattern):
    value: Expr  # an IntLit, StrLit or BoolLit (a negative number is Unary("-", IntLit))


@dataclass(eq=False)
class NamePat(Pattern):
    """A lone name: a variant with no payload (`Nothing`) or a binding of the whole value.
    The checker decides which, using the type being matched."""

    name: str


@dataclass(eq=False)
class VariantPat(Pattern):
    """`Circle(r)` or `Shape.Rect(w, h)`. `bindings` holds a name, or None for `_`."""

    enum: str | None
    variant: str
    bindings: list[str | None]


# ---- statements ----


@dataclass(eq=False)
class Stmt(Node):
    pass


@dataclass(eq=False)
class ExprStmt(Stmt):
    expr: Expr


@dataclass(eq=False)
class Assign(Stmt):
    """`target = value`, or `target: annotation = value` (a declaration)."""

    target: Expr  # Name, Index or Attribute
    annotation: TypeRef | None
    value: Expr


@dataclass(eq=False)
class AugAssign(Stmt):
    """`target += value`. `op` is the operator without the `=`, for example "+" or "//"."""

    op: str
    target: Expr
    value: Expr
    # The type of the target, filled in by the checker so the interpreter can check ranges.
    ty: Any = field(default=None, init=False, repr=False, compare=False, metadata={"hide": True})


@dataclass(eq=False)
class Pass(Stmt):
    pass


@dataclass(eq=False)
class Break(Stmt):
    pass


@dataclass(eq=False)
class Continue(Stmt):
    pass


@dataclass(eq=False)
class Return(Stmt):
    value: Expr | None


@dataclass(eq=False)
class If(Stmt):
    cond: Expr
    body: list[Stmt]
    orelse: list[Stmt]  # an `elif` is an If nested as the only statement here


@dataclass(eq=False)
class While(Stmt):
    cond: Expr
    body: list[Stmt]


@dataclass(eq=False)
class For(Stmt):
    var: str
    var_span: Span
    iterable: Expr
    body: list[Stmt]
    parallel: bool = False  # `par for`


@dataclass(eq=False)
class Case(Node):
    pattern: Pattern
    body: list[Stmt]


@dataclass(eq=False)
class Match(Stmt):
    subject: Expr
    cases: list[Case]


@dataclass(eq=False)
class Comptime(Stmt):
    body: list[Stmt]


# ---- definitions ----


@dataclass(eq=False)
class Param(Node):
    name: str
    type: TypeRef | None  # None for `self`


@dataclass(eq=False)
class FuncDef(Node):
    name: str
    name_span: Span
    params: list[Param]
    ret: TypeRef | None  # None means `-> None`
    body: list[Stmt]


@dataclass(eq=False)
class Field(Node):
    name: str
    type: TypeRef
    default: Expr | None


@dataclass(eq=False)
class StructDef(Node):
    name: str
    name_span: Span
    fields: list[Field]
    methods: list[FuncDef]
    is_model: bool = False


@dataclass(eq=False)
class Variant(Node):
    name: str
    payload: list[TypeRef]


@dataclass(eq=False)
class EnumDef(Node):
    name: str
    name_span: Span
    variants: list[Variant]


@dataclass(eq=False)
class ConstDef(Node):
    name: str
    name_span: Span
    type: TypeRef
    value: Expr


@dataclass(eq=False)
class Import(Node):
    """`import a.b` (names is None) or `from a.b import x, y` (names is ["x", "y"])."""

    path: list[str]
    names: list[str] | None


@dataclass(eq=False)
class Module(Node):
    """A whole source file: a list of FuncDef, StructDef, EnumDef and ConstDef."""

    items: list[Node] = field(default_factory=list)
