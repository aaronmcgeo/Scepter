"""Tree-walking interpreter (milestone M3).

It runs a program by walking its AST. For every kind of node there is one method that knows how to
evaluate it: `eval_binary` evaluates a Binary node, `exec_if` runs an If statement, and so on. The
two entry points are `eval` (an expression: returns a value) and `exec` (a statement: runs it).

How values are represented while the program runs:

    Scepter            Python
    ------------------ ----------------------------------------------
    i8..u64, int       int
    f32, f64, float    float
    bool, str, None    bool, str, None
    list[T]            list
    struct value       StructVal (its type and a dict of fields)
    enum value         EnumVal   (enum name, variant name, payload)
    Option and Result  EnumVal too (enums "Option" and "Result")

Control flow (`return`, `break`, `continue`) is not done with Python exceptions. `exec` returns a
signal: None means "carry on", and a Break, Continue or Return signal makes the enclosing loop or
function react. Runtime errors are `RuntimeFailure` exceptions carrying a diagnostic (E05xx).

After the type checker (M5) has run, every expression has `node.ty`. The interpreter then also
checks integer ranges and rounds f32 values; before that it works on plain Python numbers.
"""

from __future__ import annotations

import math
import operator
import struct
import sys
from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Any, TextIO

from . import ast
from .diagnostics import Diagnostic, RuntimeFailure
from .intrinsics import IMPLEMENTATIONS
from .source import Span

MAX_CALL_DEPTH = 2500  # Scepter calls; deeper than this is "stack overflow" (E0504)

INT_RANGES = {
    "i8": (-(2**7), 2**7 - 1),
    "i16": (-(2**15), 2**15 - 1),
    "i32": (-(2**31), 2**31 - 1),
    "i64": (-(2**63), 2**63 - 1),
    "u8": (0, 2**8 - 1),
    "u16": (0, 2**16 - 1),
    "u32": (0, 2**32 - 1),
    "u64": (0, 2**64 - 1),
}
INT_ALIASES = {"int": "i64"}
FLOAT_TYPES = ("f32", "f64", "float")


# ---- runtime values ----


@dataclass(eq=False)
class FuncValue:
    defn: ast.FuncDef
    owner: StructType | None = None  # set for methods


@dataclass(eq=False)
class StructType:
    name: str
    fields: list[ast.Field]
    methods: dict[str, FuncValue] = field(default_factory=dict)


@dataclass(eq=False)
class EnumType:
    name: str
    variants: dict[str, int]  # variant name -> number of payload values


@dataclass(eq=False)
class StructVal:
    stype: StructType
    fields: dict[str, Any]


@dataclass(eq=False)
class EnumVal:
    enum: str
    variant: str
    payload: tuple[Any, ...]


@dataclass(eq=False)
class EnumCtor:
    """A variant that takes a payload, like `Shape.Circle`, waiting to be called."""

    enum: str
    variant: str
    arity: int


@dataclass(eq=False)
class BoundMethod:
    receiver: Any
    func: FuncValue


@dataclass(eq=False)
class Builtin:
    name: str
    fn: Callable[[Interpreter, list[Any], ast.Call], Any]


@dataclass(eq=False)
class GradFn:
    """What `grad(f)` returns. Creating it works; calling it is not implemented in v0."""

    func: Any


class _Break:
    pass


class _Continue:
    pass


@dataclass(eq=False)
class _Return:
    value: Any


BREAK = _Break()
CONTINUE = _Continue()

OPTION = EnumType("Option", {"Some": 1, "Nothing": 0})
RESULT = EnumType("Result", {"Ok": 1, "Err": 1})


# ---- printing values ----


def to_f32(x: float) -> float:
    """Round a Python float (a 64-bit double) to the nearest 32-bit float."""
    try:
        return struct.unpack("f", struct.pack("f", x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def format_float(x: float, is_f32: bool = False) -> str:
    if is_f32 and math.isfinite(x):
        # The shortest decimal text that reads back as the same 32-bit float.
        for digits in range(1, 10):
            text = f"{x:.{digits}g}"
            if to_f32(float(text)) == x:
                return repr(float(text))
    return repr(x)


def quote(text: str) -> str:
    escaped = text.replace("\\", "\\\\").replace('"', '\\"')
    return '"' + escaped.replace("\n", "\\n").replace("\t", "\\t").replace("\0", "\\0") + '"'


class SetVal(dict):
    """A set[T]: a dict whose keys are the items, so it remembers insertion order like the C one."""


def format_value(value: Any, ty: Any = None, top: bool = True) -> str:
    """The text `print` and `str` produce. Strings are bare at the top and quoted inside others."""
    if isinstance(value, bool):  # before int: bool is a subclass of int in Python
        return "True" if value else "False"
    if value is None:
        return "None"
    if isinstance(value, str):
        return value if top else quote(value)
    if isinstance(value, float):
        return format_float(value, is_f32=getattr(ty, "name", "") == "f32")
    if isinstance(value, int):
        return str(value)
    if isinstance(value, list):
        item_ty = getattr(ty, "elem", None)
        return "[" + ", ".join(format_value(v, item_ty, False) for v in value) + "]"
    if isinstance(value, SetVal):
        if not value:
            return "set()"
        item_ty = getattr(ty, "elem", None)
        return "{" + ", ".join(format_value(k, item_ty, False) for k in value) + "}"
    if isinstance(value, dict):
        kt, vt = getattr(ty, "key", None), getattr(ty, "val", None)
        items = (
            f"{format_value(k, kt, False)}: {format_value(v, vt, False)}" for k, v in value.items()
        )
        return "{" + ", ".join(items) + "}"
    if isinstance(value, StructVal):
        parts = ", ".join(f"{k}={format_value(v, None, False)}" for k, v in value.fields.items())
        return f"{value.stype.name}({parts})"
    if isinstance(value, EnumVal):
        # Option and Result print without the enum name: Some(3), Nothing, Ok(1), Err("x").
        name = (
            value.variant if value.enum in ("Option", "Result") else f"{value.enum}.{value.variant}"
        )
        if not value.payload:
            return name
        return f"{name}({', '.join(format_value(v, None, False) for v in value.payload)})"
    if isinstance(value, FuncValue):
        return f"<function {value.defn.name}>"
    return f"<{type(value).__name__}>"


# ---- the interpreter ----


class Interpreter:
    def __init__(self, module: ast.Module, out: TextIO) -> None:
        self.module = module
        self.out = out
        self.depth = 0  # how many Scepter calls are active
        self.globals: dict[str, Any] = {}
        # Dispatch tables: node class -> the method that handles it.
        self._eval: dict[type, Callable[[Any, dict[str, Any]], Any]] = {
            ast.IntLit: self.eval_int,
            ast.FloatLit: self.eval_float,
            ast.StrLit: lambda n, f: n.value,
            ast.BoolLit: lambda n, f: n.value,
            ast.NoneLit: lambda n, f: None,
            ast.Name: self.eval_name,
            ast.ListLit: self.eval_list,
            ast.Unary: self.eval_unary,
            ast.Binary: self.eval_binary,
            ast.Ternary: self.eval_ternary,
            ast.Call: self.eval_call,
            ast.Index: self.eval_index,
            ast.Attribute: self.eval_attribute,
        }
        self._exec: dict[type, Callable[[Any, dict[str, Any]], Any]] = {
            ast.ExprStmt: self.exec_expr,
            ast.Assign: self.exec_assign,
            ast.AugAssign: self.exec_aug_assign,
            ast.Pass: lambda n, f: None,
            ast.Break: lambda n, f: BREAK,
            ast.Continue: lambda n, f: CONTINUE,
            ast.Return: self.exec_return,
            ast.If: self.exec_if,
            ast.While: self.exec_while,
            ast.For: self.exec_for,
            ast.Match: self.exec_match,
            ast.Comptime: lambda n, f: self.exec_block(n.body, f),
        }
        self.install_builtins()
        self.load_definitions()

    # ---- errors ----

    def error(self, code: str, title: str, span: Span, label: str = "") -> RuntimeFailure:
        return RuntimeFailure(Diagnostic(code, title, span, label))

    # ---- setting up the program ----

    def load_definitions(self) -> None:
        """Register every function, struct and enum, then evaluate the constants in file order."""
        consts: list[ast.ConstDef] = []
        for item in self.module.items:
            if isinstance(item, ast.FuncDef):
                self.globals[item.name] = FuncValue(item)
            elif isinstance(item, ast.StructDef):
                stype = StructType(item.name, item.fields)
                for method in item.methods:
                    stype.methods[method.name] = FuncValue(method, stype)
                self.globals[item.name] = stype
            elif isinstance(item, ast.EnumDef):
                enum = EnumType(item.name, {v.name: len(v.payload) for v in item.variants})
                self.globals[item.name] = enum
            elif isinstance(item, ast.ConstDef):
                consts.append(item)
        for const in consts:
            self.globals[const.name] = self.coerce(self.eval(const.value, {}), const.type)

    def run_main(self) -> None:
        main = self.globals.get("main")
        if not isinstance(main, FuncValue):
            span = self.module.span
            raise self.error("E0304", "no `main` function", span, "the program has nothing to run")
        self.call_function(main, [], main.defn)

    # ---- evaluating expressions ----

    def eval(self, node: ast.Expr, frame: dict[str, Any]) -> Any:
        return self._eval[type(node)](node, frame)

    def eval_int(self, node: ast.IntLit, frame: dict[str, Any]) -> Any:
        if node.ty is not None and node.ty.name in FLOAT_TYPES:
            return float(node.value)  # the checker decided this integer literal is a float
        return node.value

    def eval_float(self, node: ast.FloatLit, frame: dict[str, Any]) -> float:
        return to_f32(node.value) if node.ty is not None and node.ty.name == "f32" else node.value

    def eval_name(self, node: ast.Name, frame: dict[str, Any]) -> Any:
        try:
            return frame[node.id]
        except KeyError:
            pass
        try:
            return self.globals[node.id]
        except KeyError:
            raise self.error("E0301", f"undefined name `{node.id}`", node.span) from None

    def eval_list(self, node: ast.ListLit, frame: dict[str, Any]) -> list[Any]:
        return [self.eval(item, frame) for item in node.items]

    def eval_unary(self, node: ast.Unary, frame: dict[str, Any]) -> Any:
        value = self.eval(node.operand, frame)
        if node.op == "not":
            return not value
        if node.op == "~":
            ty = getattr(node, "ty", None)
            name = INT_ALIASES.get(ty.name, ty.name) if ty is not None else ""
            if name in INT_RANGES and INT_RANGES[name][0] == 0:
                return value ^ INT_RANGES[name][1]  # unsigned: flip the bits inside the width
            return ~value
        return self.check_number(-value, node)

    def eval_ternary(self, node: ast.Ternary, frame: dict[str, Any]) -> Any:
        branch = node.then if self.eval(node.cond, frame) else node.otherwise
        return self.eval(branch, frame)

    def eval_binary(self, node: ast.Binary, frame: dict[str, Any]) -> Any:
        op = node.op
        left = self.eval(node.left, frame)
        # `and` and `or` short-circuit: the right side is only evaluated if it is needed.
        if op == "and":
            return left and self.eval(node.right, frame)
        if op == "or":
            return left or self.eval(node.right, frame)
        return self.binary_op(op, left, self.eval(node.right, frame), node)

    def binary_op(self, op: str, a: Any, b: Any, node: ast.Node) -> Any:
        simple = SIMPLE_OPS.get(op)
        if simple is not None:
            return self.check_number(simple(a, b), node)
        if op in ("/", "//", "%"):
            if b == 0:
                raise self.error("E0501", "division by zero", node.span, "the divisor is zero")
            if op == "/":
                return self.check_number(a / b, node)
            return self.check_number(a // b if op == "//" else a % b, node)
        if op == "**":
            return self.check_number(self.power(a, b, node), node)
        if op in ("<<", ">>"):
            if not 0 <= b < 64:
                raise self.error("E0505", "invalid shift amount", node.span, f"shift by {b}")
            return self.check_number(a << b if op == "<<" else a >> b, node)
        raise self.error("E0506", f"operator `{op}` is not implemented", node.span)

    def power(self, a: Any, b: Any, node: ast.Node) -> Any:
        if isinstance(a, int) and isinstance(b, int):
            if b < 0:
                raise self.error("E0505", "negative exponent for an integer", node.span)
            return a**b
        try:
            result = a**b
        except ZeroDivisionError:
            raise self.error(
                "E0501", "division by zero", node.span, "zero to a negative power"
            ) from None
        except OverflowError:
            raise self.error("E0503", "result is too large", node.span) from None
        if isinstance(result, complex):
            raise self.error("E0505", "result is not a real number", node.span)
        return result

    def check_number(self, value: Any, node: ast.Node) -> Any:
        """After an arithmetic operation: keep integers in range and round f32 values.

        This needs the type the checker found. Without it (before M5) the value is left alone.
        """
        ty = getattr(node, "ty", None)
        if ty is None or isinstance(value, bool):
            return value
        name = INT_ALIASES.get(ty.name, ty.name)
        if name in INT_RANGES and isinstance(value, int):
            low, high = INT_RANGES[name]
            if not low <= value <= high:
                raise self.error("E0503", "integer overflow", node.span, f"does not fit in {name}")
        elif name == "f32" and isinstance(value, float):
            return to_f32(value)
        return value

    def eval_index(self, node: ast.Index, frame: dict[str, Any]) -> Any:
        container = self.eval(node.obj, frame)
        index = self.eval(node.index, frame)
        if isinstance(container, dict):
            self.check_key(container, index, node.index)
            return container[index]
        self.check_index(container, index, node.index)
        return container[index]

    def check_key(self, d: dict[Any, Any], key: Any, at: ast.Node) -> None:
        if key not in d:
            raise self.error(
                "E0507", "key not found", at.span, f"the key is {format_value(key, None, False)}"
            )

    def check_index(self, container: list[Any], index: int, at: ast.Node) -> None:
        if not 0 <= index < len(container):
            raise self.error(
                "E0502",
                "index out of range",
                at.span,
                f"the index is {index}, but the list has {len(container)} items",
            )

    def eval_attribute(self, node: ast.Attribute, frame: dict[str, Any]) -> Any:
        obj = self.eval(node.obj, frame)
        return self.member(obj, node.name, node)

    def member(self, obj: Any, name: str, node: ast.Attribute) -> Any:
        """`obj.name`: a field, a method, a list method or an enum variant."""
        if isinstance(obj, StructVal):
            if name in obj.fields:
                return obj.fields[name]
            method = obj.stype.methods.get(name)
            if method is not None:
                return BoundMethod(obj, method)
        elif isinstance(obj, EnumType):
            arity = obj.variants.get(name)
            if arity == 0:
                return EnumVal(obj.name, name, ())
            if arity is not None:
                return EnumCtor(obj.name, name, arity)
        elif isinstance(obj, dict) and name in (
            SET_METHODS if isinstance(obj, SetVal) else DICT_METHODS
        ):
            return Builtin(name, lambda it, args, call, m=obj: map_method(m, name, args))
        elif isinstance(obj, list) and name in LIST_METHODS:
            return Builtin(
                name, lambda it, args, call, lst=obj: list_method(it, lst, name, args, call)
            )
        raise self.error("E0404", f"no field or method `{name}`", node.name_span)

    # ---- calls ----

    def eval_call(self, node: ast.Call, frame: dict[str, Any]) -> Any:
        callee = self.eval(node.func, frame)
        args = [self.eval(a.value, frame) for a in node.args if a.name is None]
        keywords = {a.name: self.eval(a.value, frame) for a in node.args if a.name is not None}
        return self.call_value(callee, args, keywords, node)

    def call_value(
        self, callee: Any, args: list[Any], keywords: dict[str, Any], node: ast.Call
    ) -> Any:
        if isinstance(callee, FuncValue):
            return self.call_function(callee, args, node)
        if isinstance(callee, BoundMethod):
            return self.call_function(callee.func, [callee.receiver, *args], node)
        if isinstance(callee, Builtin):
            return callee.fn(self, args, node)
        if isinstance(callee, StructType):
            return self.construct(callee, args, keywords)
        if isinstance(callee, EnumCtor):
            return EnumVal(callee.enum, callee.variant, tuple(args))
        if isinstance(callee, GradFn):
            raise self.error("E0506", "`grad` is not implemented in v0", node.span)
        raise self.error("E0409", "this value is not callable", node.func.span)

    def call_function(self, func: FuncValue, args: list[Any], at: ast.Node) -> Any:
        defn = func.defn
        self.depth += 1
        if self.depth > MAX_CALL_DEPTH:
            raise self.error("E0504", "stack overflow", at.span, "recursion is too deep")
        try:
            frame: dict[str, Any] = {}
            for param, value in zip(defn.params, args, strict=False):
                frame[param.name] = self.coerce(value, param.type)
            signal = self.exec_block(defn.body, frame)
            result = signal.value if isinstance(signal, _Return) else None
            return self.coerce(result, defn.ret)
        finally:
            self.depth -= 1

    def construct(self, stype: StructType, args: list[Any], keywords: dict[str, Any]) -> StructVal:
        values: dict[str, Any] = {}
        for fld, value in zip(stype.fields, args, strict=False):
            values[fld.name] = value
        values.update(keywords)
        fields: dict[str, Any] = {}
        for fld in stype.fields:  # in declaration order, with defaults filled in
            if fld.name in values:
                fields[fld.name] = self.coerce(values[fld.name], fld.type)
            elif fld.default is not None:
                fields[fld.name] = self.coerce(self.eval(fld.default, {}), fld.type)
        return StructVal(stype, fields)

    def coerce(self, value: Any, type_ref: ast.TypeRef | None) -> Any:
        """Before M5 only: an integer stored where a float type was declared becomes a float.

        (After the checker has run, a literal that is meant to be a float is typed as one and
        evaluates to a float on its own, so this never changes anything.)
        """
        if type_ref is not None and type_ref.name in FLOAT_TYPES and type(value) is int:
            return float(value)
        return value

    # ---- statements ----

    def exec_block(self, stmts: list[ast.Stmt], frame: dict[str, Any]) -> Any:
        for stmt in stmts:
            signal = self._exec[type(stmt)](stmt, frame)
            if signal is not None:
                return signal  # a break, continue or return: stop this block
        return None

    def exec_expr(self, node: ast.ExprStmt, frame: dict[str, Any]) -> None:
        self.eval(node.expr, frame)

    def exec_assign(self, node: ast.Assign, frame: dict[str, Any]) -> None:
        value = self.eval(node.value, frame)
        if node.annotation is not None:
            value = self.coerce(value, node.annotation)
        self.store(node.target, value, frame)

    def store(self, target: ast.Expr, value: Any, frame: dict[str, Any]) -> None:
        if isinstance(target, ast.Name):
            frame[target.id] = value
        elif isinstance(target, ast.Index):
            container = self.eval(target.obj, frame)
            index = self.eval(target.index, frame)
            if not isinstance(container, dict):
                self.check_index(container, index, target.index)
            container[index] = value
        elif isinstance(target, ast.Attribute):
            obj = self.eval(target.obj, frame)
            if not isinstance(obj, StructVal) or target.name not in obj.fields:
                raise self.error("E0404", f"no field `{target.name}`", target.name_span)
            field_type = next(f.type for f in obj.stype.fields if f.name == target.name)
            obj.fields[target.name] = self.coerce(value, field_type)

    def exec_aug_assign(self, node: ast.AugAssign, frame: dict[str, Any]) -> None:
        # `x += v` reads the target, applies the operator, and writes the result back.
        # The target's own parts (`xs`, `i` in `xs[i] += 1`) are evaluated only once.
        target = node.target
        value = self.eval(node.value, frame)
        if isinstance(target, ast.Name):
            current = self.eval_name(target, frame)
            frame[target.id] = self.binary_op(node.op, current, value, node)
        elif isinstance(target, ast.Index):
            container = self.eval(target.obj, frame)
            index = self.eval(target.index, frame)
            if isinstance(container, dict):
                self.check_key(container, index, target.index)
            else:
                self.check_index(container, index, target.index)
            container[index] = self.binary_op(node.op, container[index], value, node)
        elif isinstance(target, ast.Attribute):
            obj = self.eval(target.obj, frame)
            current = self.member(obj, target.name, target)
            self.store_field(obj, target, self.binary_op(node.op, current, value, node))

    def store_field(self, obj: Any, target: ast.Attribute, value: Any) -> None:
        obj.fields[target.name] = value

    def exec_return(self, node: ast.Return, frame: dict[str, Any]) -> _Return:
        return _Return(None if node.value is None else self.eval(node.value, frame))

    def exec_if(self, node: ast.If, frame: dict[str, Any]) -> Any:
        branch = node.body if self.eval(node.cond, frame) else node.orelse
        return self.exec_block(branch, frame)

    def exec_while(self, node: ast.While, frame: dict[str, Any]) -> Any:
        while self.eval(node.cond, frame):
            signal = self.exec_block(node.body, frame)
            if signal is BREAK:
                break
            if isinstance(signal, _Return):
                return signal
        return None

    def exec_for(self, node: ast.For, frame: dict[str, Any]) -> Any:
        for item in self.iterate(node.iterable, frame):
            frame[node.var] = item
            signal = self.exec_block(node.body, frame)
            if signal is BREAK:
                break
            if isinstance(signal, _Return):
                return signal
        return None

    def iterate(self, iterable: ast.Expr, frame: dict[str, Any]) -> Any:
        """What a `for` loop walks over: a `range(...)` call, or a list (copied first)."""
        if (
            isinstance(iterable, ast.Call)
            and isinstance(iterable.func, ast.Name)
            and iterable.func.id == "range"
            and "range" not in frame
        ):
            bounds = [self.eval(a.value, frame) for a in iterable.args]
            if len(bounds) == 3 and bounds[2] == 0:
                raise self.error("E0505", "range step cannot be zero", iterable.args[2].span)
            return range(*bounds)
        return list(self.eval(iterable, frame))

    def exec_match(self, node: ast.Match, frame: dict[str, Any]) -> Any:
        subject = self.eval(node.subject, frame)
        for case in node.cases:
            bindings = self.match_pattern(case.pattern, subject, frame)
            if bindings is not None:
                frame.update(bindings)
                return self.exec_block(case.body, frame)
        raise self.error("E0405", "no case matched", node.span, "the match is not exhaustive")

    def match_pattern(
        self, pat: ast.Pattern, value: Any, frame: dict[str, Any]
    ) -> dict[str, Any] | None:
        """The names a pattern binds if it fits `value`, or None if it does not fit."""
        if isinstance(pat, ast.WildcardPat):
            return {}
        if isinstance(pat, ast.LiteralPat):
            return {} if self.eval(pat.value, frame) == value else None
        if isinstance(pat, ast.NamePat):
            # A lone name is a variant without payload if the value's enum has one with that
            # name (`Nothing`, `Empty`); otherwise it binds the whole value.
            if isinstance(value, EnumVal) and self.has_variant(value.enum, pat.name):
                return {} if value.variant == pat.name else None
            return {pat.name: value}
        if isinstance(pat, ast.VariantPat):
            if not isinstance(value, EnumVal) or value.variant != pat.variant:
                return None
            bindings: dict[str, Any] = {}
            for name, item in zip(pat.bindings, value.payload, strict=False):
                if name is not None:
                    bindings[name] = item
            return bindings
        return None

    def has_variant(self, enum_name: str, variant: str) -> bool:
        enum = {"Option": OPTION, "Result": RESULT}.get(enum_name) or self.globals.get(enum_name)
        return isinstance(enum, EnumType) and variant in enum.variants

    # ---- built-in functions ----

    def install_builtins(self) -> None:
        g = self.globals
        for name, fn in {
            "print": builtin_print,
            "str": builtin_str,
            "len": builtin_len,
            "abs": builtin_abs,
            "min": builtin_min,
            "max": builtin_max,
            "sqrt": builtin_sqrt,
            "range": builtin_range,
            "grad": builtin_grad,
        }.items():
            g[name] = Builtin(name, fn)
        for type_name in (*INT_RANGES, "int"):
            g[type_name] = Builtin(type_name, make_int_conversion(type_name))
        for type_name in FLOAT_TYPES:
            g[type_name] = Builtin(type_name, make_float_conversion(type_name))
        g["dict"] = Builtin("dict", lambda it, args, call: {})
        g["set"] = Builtin("set", lambda it, args, call: SetVal())
        for name, impl in IMPLEMENTATIONS.items():
            g[name] = Builtin(name, lambda it, args, call, impl=impl: impl(*args))
        g["Some"] = EnumCtor("Option", "Some", 1)
        g["Nothing"] = EnumVal("Option", "Nothing", ())
        g["Ok"] = EnumCtor("Result", "Ok", 1)
        g["Err"] = EnumCtor("Result", "Err", 1)


SIMPLE_OPS: dict[str, Callable[[Any, Any], Any]] = {
    "+": operator.add,
    "-": operator.sub,
    "*": operator.mul,
    "&": operator.and_,
    "|": operator.or_,
    "^": operator.xor,
    "==": operator.eq,
    "!=": operator.ne,
    "<": operator.lt,
    "<=": operator.le,
    ">": operator.gt,
    ">=": operator.ge,
}


# ---- the built-in functions ----


def arg_ty(call: ast.Call, index: int) -> Any:
    """The static type of argument `index` of a call (known after the checker has run)."""
    return call.args[index].value.ty if index < len(call.args) else None


DICT_METHODS = frozenset({"get", "get_or", "contains", "remove", "keys", "values", "clear", "copy"})
SET_METHODS = frozenset({"add", "contains", "remove", "items", "clear", "copy"})


def map_method(m: dict[Any, Any], name: str, args: list[Any]) -> Any:
    """Methods of dict and set; each matches the C version generated by the compiler."""
    if name == "get":
        return (
            EnumVal("Option", "Some", (m[args[0]],))
            if args[0] in m
            else EnumVal("Option", "Nothing", ())
        )
    if name == "get_or":
        return m.get(args[0], args[1])
    if name == "contains":
        return args[0] in m
    if name == "remove":
        if args[0] in m:
            del m[args[0]]
            return True
        return False
    if name in ("keys", "items"):
        return list(m.keys())
    if name == "values":
        return list(m.values())
    if name == "clear":
        m.clear()
        return None
    if name == "add":
        m[args[0]] = True
        return None
    if name == "copy":
        return SetVal(m) if isinstance(m, SetVal) else dict(m)
    raise AssertionError(name)


LIST_METHODS = frozenset(
    {"append", "pop", "insert", "remove", "index", "contains", "sort", "reverse", "clear"}
    | {"extend", "copy"}
)


def list_method(it: Interpreter, lst: list[Any], name: str, args: list[Any], call: ast.Call) -> Any:
    """The list methods; each matches the C version in runtime/scepter_rt.h."""
    if name == "append":
        lst.append(args[0])
    elif name == "pop":
        if not lst:
            raise it.error("E0502", "index out of range", call.span, "the list is empty")
        return lst.pop()
    elif name == "insert":
        lst.insert(args[0], args[1])
    elif name == "remove":
        for i, v in enumerate(lst):
            if v == args[0]:
                del lst[i]
                return True
        return False
    elif name == "index":
        return next((i for i, v in enumerate(lst) if v == args[0]), -1)
    elif name == "contains":
        return any(v == args[0] for v in lst)
    elif name == "sort":
        lst.sort()
    elif name == "reverse":
        lst.reverse()
    elif name == "clear":
        lst.clear()
    elif name == "extend":
        lst.extend(list(args[0]))
    elif name == "copy":
        return list(lst)
    return None


def builtin_print(it: Interpreter, args: list[Any], call: ast.Call) -> None:
    text = " ".join(format_value(v, arg_ty(call, i)) for i, v in enumerate(args))
    it.out.write(text + "\n")


def builtin_str(it: Interpreter, args: list[Any], call: ast.Call) -> str:
    return format_value(args[0], arg_ty(call, 0))


def builtin_len(it: Interpreter, args: list[Any], call: ast.Call) -> int:
    return len(args[0])


def builtin_abs(it: Interpreter, args: list[Any], call: ast.Call) -> Any:
    return it.check_number(abs(args[0]), call)


def builtin_min(it: Interpreter, args: list[Any], call: ast.Call) -> Any:
    return min(args[0], args[1])


def builtin_max(it: Interpreter, args: list[Any], call: ast.Call) -> Any:
    return max(args[0], args[1])


def builtin_sqrt(it: Interpreter, args: list[Any], call: ast.Call) -> float:
    if args[0] < 0:
        raise it.error("E0505", "square root of a negative number", call.args[0].span)
    return it.check_number(math.sqrt(args[0]), call)


def builtin_range(it: Interpreter, args: list[Any], call: ast.Call) -> Any:
    raise it.error("E0505", "`range` can only be used in a `for` loop", call.span)


def builtin_grad(it: Interpreter, args: list[Any], call: ast.Call) -> GradFn:
    return GradFn(args[0])


def make_int_conversion(type_name: str) -> Callable[[Interpreter, list[Any], ast.Call], int]:
    low, high = INT_RANGES[INT_ALIASES.get(type_name, type_name)]

    def convert(it: Interpreter, args: list[Any], call: ast.Call) -> int:
        value = args[0]
        if isinstance(value, float):
            if not math.isfinite(value):
                raise it.error("E0503", f"cannot convert {value} to {type_name}", call.span)
            value = math.trunc(value)  # toward zero
        if not low <= value <= high:
            raise it.error(
                "E0503", "integer overflow", call.span, f"{value} does not fit in {type_name}"
            )
        return int(value)

    return convert


def make_float_conversion(type_name: str) -> Callable[[Interpreter, list[Any], ast.Call], float]:
    def convert(it: Interpreter, args: list[Any], call: ast.Call) -> float:
        value = float(args[0])
        return to_f32(value) if type_name == "f32" else value

    return convert


# ---- entry point ----


def interpret(module: ast.Module, out: TextIO = sys.stdout) -> None:
    """Run the program: evaluate the constants, then call `main`.

    Raises RuntimeFailure with an E05xx diagnostic for the first runtime error.
    """
    limit = sys.getrecursionlimit()
    sys.setrecursionlimit(max(limit, 200_000))  # each Scepter call uses several Python frames
    try:
        Interpreter(module, out).run_main()
    except RecursionError:
        raise RuntimeFailure(
            Diagnostic("E0504", "stack overflow", module.span, "recursion is too deep")
        ) from None
    finally:
        sys.setrecursionlimit(limit)
