"""Type checker (milestone M5).

The checker reads the AST and rejects programs that cannot be right, before anything runs:
undefined names, wrong types, wrong argument counts, unknown fields, a `match` that forgets a
case, a function that can reach its end without returning. It also writes the type of every
expression into `node.ty`, which the interpreter uses (integer ranges, f32 rounding, printing).

It works in three passes over the module:

  1. declare   collect the names of every function, struct, enum and constant (duplicates are
               errors), so definitions can use each other in any order;
  2. resolve   turn the written types (`TypeRef`) into real `Type` values: struct fields, enum
               payloads, function signatures, constants;
  3. check     walk every function body, method body, default value and constant, checking each
               statement and expression.

THE CENTRAL IDEA: every expression is checked with an optional *expected type*:

    infer(expr, expected)  ->  the type of expr

The expected type is a hint that lets the checker type things that have no type on their own:
the literal `1` becomes an f64 where an f64 is expected, `[]` becomes a `list[i64]`, `Nothing`
becomes an `Option[str]`. It is never forced: the caller compares the result with what it needs.

Errors are collected, not raised one at a time. An expression that already has an error gets the
special type ERROR, which matches everything, so one mistake does not cause a pile of follow-ups.
"""

from __future__ import annotations

import difflib
from collections.abc import Iterable
from dataclasses import dataclass, field

from . import ast
from .diagnostics import CompileError, Diagnostic
from .intrinsics import SIGNATURES as INTRINSICS
from .race import Func, ParLoop, check_races
from .source import Source, Span
from .types import (
    BOOL,
    ERROR,
    F64,
    I64,
    INT_RANGES,
    NONE,
    PRIMITIVES,
    SIGNED_TYPES,
    STR,
    DictT,
    EnumT,
    ErrorT,
    FuncT,
    ListT,
    OptionT,
    Prim,
    ResultT,
    SetT,
    StructT,
    TensorT,
    Type,
    is_float,
    is_int,
    is_numeric,
)

ARITHMETIC = frozenset({"+", "-", "*", "/", "//", "%", "**"})
BITWISE = frozenset({"&", "|", "^", "<<", ">>"})
EQUALITY = frozenset({"==", "!="})
ORDERING = frozenset({"<", "<=", ">", ">="})

# Built-in functions and constructors: names that are always visible (DQ-06: ordinary names).
CONVERSIONS = frozenset(name for name in PRIMITIVES if name not in ("bool", "str", "None"))
BUILTIN_FUNCTIONS = (
    frozenset(
        {"print", "str", "len", "abs", "min", "max", "sqrt", "range", "grad", "Some", "Ok", "Err"}
        | {"dict", "set"}
    )
    | CONVERSIONS
)
BUILTIN_VALUES = frozenset({"Nothing"})
LIST_METHODS = frozenset(
    {"append", "pop", "insert", "remove", "index", "contains", "sort", "reverse", "clear"}
    | {"extend", "copy"}
)
BUILTIN_TYPE_NAMES = frozenset({"list", "Option", "Result", "Tensor", "dict", "set"})
DICT_METHODS = frozenset({"get", "get_or", "contains", "remove", "keys", "values", "clear", "copy"})
SET_METHODS = frozenset({"add", "contains", "remove", "items", "clear", "copy"})


def hashable(t: Type) -> bool:
    """Dict keys and set items: integers, bool and str."""
    return is_int(t) or t in (BOOL, STR)


@dataclass
class FuncSig:
    name: str
    params: list[Type]
    ret: Type
    node: ast.FuncDef


@dataclass
class StructInfo:
    name: str
    node: ast.StructDef
    fields: dict[str, Type] = field(default_factory=dict)
    defaults: set[str] = field(default_factory=set)
    methods: dict[str, FuncSig] = field(default_factory=dict)


@dataclass
class EnumInfo:
    name: str
    node: ast.EnumDef
    variants: dict[str, list[Type]] = field(default_factory=dict)


def check(module: ast.Module, source: Source) -> None:
    """Check names, scopes and types. Raises CompileError with E03xx and E04xx diagnostics."""
    _Checker(module, source).run()


def literal_like(e: ast.Expr) -> bool:
    """A number written without a type suffix: its type can adapt to its surroundings."""
    if isinstance(e, ast.IntLit | ast.FloatLit):
        return e.suffix == ""
    if isinstance(e, ast.Unary):
        return e.op == "-" and literal_like(e.operand)
    if isinstance(e, ast.Binary):
        return e.op in ARITHMETIC and literal_like(e.left) and literal_like(e.right)
    return False


def suggest(name: str, candidates: Iterable[str]) -> str | None:
    """The one candidate that is clearly close to `name`, for "did you mean" help."""
    close = difflib.get_close_matches(name, list(candidates), n=1, cutoff=0.7)
    return close[0] if close else None


class _Checker:
    def __init__(self, module: ast.Module, source: Source) -> None:
        self.module = module
        self.source = source
        self.errors: list[Diagnostic] = []
        self.structs: dict[str, StructInfo] = {}
        self.enums: dict[str, EnumInfo] = {}
        self.funcs: dict[str, FuncSig] = {}
        self.consts: dict[str, Type] = {}
        # Local variables: a stack of scopes, innermost last. Each block pushes one.
        self.scopes: list[dict[str, Type]] = [{}]
        self.loop_depth = 0
        self.ret: Type = NONE  # the declared return type of the function being checked
        self.par_loops: list[ParLoop] = []  # every `par for`, for the race checker

    # ---- reporting errors ----

    def error(self, code: str, title: str, span: Span, label: str = "", help: str = "") -> ErrorT:
        self.errors.append(Diagnostic(code, title, span, label, help))
        return ERROR

    def run(self) -> None:
        self.declare_names()
        self.resolve_signatures()
        self.check_bodies()
        if not self.errors:
            self.errors = check_races(self.race_funcs(), set(self.consts), self.par_loops)
        if self.errors:
            self.errors.sort(key=lambda d: d.span.start)
            raise CompileError(self.errors)

    def race_funcs(self) -> dict[str, Func]:
        """Every function and method (`Struct.method`) for the race checker (race.py)."""
        out = {
            name: Func([p.name for p in sig.node.params], sig.node.body)
            for name, sig in self.funcs.items()
        }
        for sname, info in self.structs.items():
            for mname, sig in info.methods.items():
                out[f"{sname}.{mname}"] = Func([p.name for p in sig.node.params], sig.node.body)
        return out

    # ================= pass 1: declare names =================

    def declare_global(self, name: str, span: Span) -> bool:
        taken = (
            name in self.structs or name in self.enums or name in self.funcs or name in self.consts
        )
        if taken:
            self.error("E0302", f"`{name}` is already defined", span, "this name is used twice")
        elif name in BUILTIN_FUNCTIONS or name in PRIMITIVES or name in BUILTIN_TYPE_NAMES:
            self.error("E0302", f"`{name}` is a built-in name", span, "choose another name")
        else:
            return True
        return False

    def declare_names(self) -> None:
        for item in self.module.items:
            if isinstance(item, ast.FuncDef):
                if self.declare_global(item.name, item.name_span):
                    self.funcs[item.name] = FuncSig(item.name, [], NONE, item)
            elif isinstance(item, ast.StructDef):
                if self.declare_global(item.name, item.name_span):
                    self.structs[item.name] = StructInfo(item.name, item)
            elif isinstance(item, ast.EnumDef):
                if self.declare_global(item.name, item.name_span):
                    self.enums[item.name] = EnumInfo(item.name, item)
            elif isinstance(item, ast.ConstDef) and self.declare_global(item.name, item.name_span):
                self.consts[item.name] = ERROR  # real type in pass 2

    # ================= pass 2: resolve signatures =================

    def resolve_type(self, ref: ast.TypeRef) -> Type:
        """Turn a type written in the source into a Type (or report E0303)."""
        name = ref.name
        if name in PRIMITIVES:
            return self.no_args(ref, PRIMITIVES[name])
        if name == "list":
            return ListT(self.one_arg(ref)) if self.arity(ref, 1) else ERROR
        if name == "Option":
            return OptionT(self.one_arg(ref)) if self.arity(ref, 1) else ERROR
        if name == "Result":
            if not self.arity(ref, 2):
                return ERROR
            return ResultT(self.type_arg(ref.args[0]), self.type_arg(ref.args[1]))
        if name == "Tensor":
            return self.resolve_tensor(ref)
        if name in ("dict", "set"):
            if not self.arity(ref, 2 if name == "dict" else 1):
                return ERROR
            key = self.type_arg(ref.args[0])
            if not isinstance(key, ErrorT) and not hashable(key):
                what = "keys" if name == "dict" else "items"
                return self.error(
                    "E0303",
                    f"`{name}` {what} must be integers, bool or str",
                    ref.args[0].span,
                    f"found {key}",
                )
            if name == "set":
                return ERROR if isinstance(key, ErrorT) else SetT(key)
            val = self.type_arg(ref.args[1])
            if isinstance(key, ErrorT) or isinstance(val, ErrorT):
                return ERROR
            return DictT(key, val)
        if name in self.structs:
            return self.no_args(ref, StructT(name))
        if name in self.enums:
            return self.no_args(ref, EnumT(name))
        known = [*PRIMITIVES, *BUILTIN_TYPE_NAMES, *self.structs, *self.enums]
        guess = suggest(name, known)
        return self.error(
            "E0303",
            f"unknown type `{name}`",
            ref.span,
            "this type does not exist",
            f"did you mean `{guess}`?" if guess else "",
        )

    def no_args(self, ref: ast.TypeRef, t: Type) -> Type:
        if ref.args:
            return self.error("E0303", f"`{ref.name}` takes no type arguments", ref.span)
        return t

    def arity(self, ref: ast.TypeRef, n: int) -> bool:
        if len(ref.args) != n:
            self.error(
                "E0303",
                f"`{ref.name}` takes {n} type argument{'s' if n != 1 else ''}",
                ref.span,
                f"found {len(ref.args)}",
            )
            return False
        return True

    def type_arg(self, arg: ast.TypeRef | ast.IntDim) -> Type:
        if isinstance(arg, ast.IntDim):
            return self.error("E0303", "expected a type, found a number", arg.span)
        return self.resolve_type(arg)

    def one_arg(self, ref: ast.TypeRef) -> Type:
        return self.type_arg(ref.args[0])

    def resolve_tensor(self, ref: ast.TypeRef) -> Type:
        if len(ref.args) < 2:
            return self.error(
                "E0303",
                "`Tensor` needs an element type and at least one dimension",
                ref.span,
                "for example Tensor[f32, 3, 784]",
            )
        dtype = self.type_arg(ref.args[0])
        if isinstance(dtype, ErrorT):
            return ERROR
        if not isinstance(dtype, Prim) or not is_numeric(dtype):
            return self.error("E0303", "a tensor holds numbers", ref.args[0].span, f"found {dtype}")
        dims: list[int | str] = []
        for arg in ref.args[1:]:
            if isinstance(arg, ast.IntDim):
                dims.append(arg.value)
            elif not arg.args:
                dims.append(arg.name)  # a symbolic dimension such as B
            else:
                return self.error("E0303", "a dimension is a number or a name", arg.span)
        return TensorT(dtype, tuple(dims))

    def resolve_signatures(self) -> None:
        for info in self.enums.values():
            for variant in info.node.variants:
                if variant.name in info.variants:
                    self.error("E0302", f"variant `{variant.name}` is defined twice", variant.span)
                    continue
                info.variants[variant.name] = [self.resolve_type(t) for t in variant.payload]
        for sinfo in self.structs.values():
            self.resolve_struct(sinfo)
        for sig in self.funcs.values():
            self.resolve_function(sig, method_of=None)
        for item in self.module.items:
            if isinstance(item, ast.ConstDef) and item.name in self.consts:
                self.consts[item.name] = self.resolve_type(item.type)

    def resolve_struct(self, info: StructInfo) -> None:
        for fld in info.node.fields:
            if fld.name in info.fields:
                self.error("E0302", f"field `{fld.name}` is defined twice", fld.span)
                continue
            info.fields[fld.name] = self.resolve_type(fld.type)
            if fld.default is not None:
                info.defaults.add(fld.name)
        for method in info.node.methods:
            if method.name in info.methods or method.name in info.fields:
                self.error("E0302", f"`{method.name}` is defined twice", method.name_span)
                continue
            sig = FuncSig(method.name, [], NONE, method)
            self.resolve_function(sig, method_of=info)
            info.methods[method.name] = sig

    def resolve_function(self, sig: FuncSig, method_of: StructInfo | None) -> None:
        node = sig.node
        params = node.params
        if method_of is not None:
            if not params or params[0].name != "self" or params[0].type is not None:
                self.error(
                    "E0402",
                    "a method must take `self` as its first parameter",
                    node.name_span,
                    help="write `def name(self, ...)`",
                )
            params = params[1:]
        seen: set[str] = set()
        for param in params:
            if param.name == "self":
                self.error("E0402", "`self` is only the first parameter of a method", param.span)
            elif param.name in seen:
                self.error("E0302", f"parameter `{param.name}` is defined twice", param.span)
            seen.add(param.name)
            sig.params.append(self.resolve_type(param.type) if param.type else ERROR)
        sig.ret = self.resolve_type(node.ret) if node.ret is not None else NONE

    # ================= pass 3: check the bodies =================

    def check_bodies(self) -> None:
        for item in self.module.items:
            if isinstance(item, ast.ConstDef):
                if item.name in self.consts:
                    self.check(item.value, self.consts[item.name])
            elif isinstance(item, ast.StructDef):
                self.check_struct(item)
        for sig in self.funcs.values():
            self.check_function(sig, None)
        self.check_main()

    def check_struct(self, node: ast.StructDef) -> None:
        info = self.structs.get(node.name)
        if info is None or info.node is not node:
            return
        for fld in node.fields:
            if fld.default is not None and fld.name in info.fields:
                self.check(fld.default, info.fields[fld.name])
        for method in node.methods:
            sig = info.methods.get(method.name)
            if sig is not None and sig.node is method:
                self.check_function(sig, info)

    def check_main(self) -> None:
        main = self.funcs.get("main")
        if main is None:
            self.error(
                "E0304",
                "no `main` function",
                Span(1, 1, 0, 0),
                "the program has nothing to run",
                "add `def main():`",
            )
        elif main.params or main.ret != NONE:
            self.error(
                "E0402",
                "`main` takes no parameters and returns nothing",
                main.node.name_span,
            )

    def check_function(self, sig: FuncSig, owner: StructInfo | None) -> None:
        node = sig.node
        self.scopes = [{}]
        self.loop_depth = 0
        self.ret = sig.ret
        if owner is not None:
            self.scopes[0]["self"] = StructT(owner.name)
        params = node.params[1:] if owner is not None else node.params
        for param, ptype in zip(params, sig.params, strict=False):
            self.scopes[0][param.name] = ptype
        self.check_statements(node.body)
        if sig.ret != NONE and not isinstance(sig.ret, ErrorT) and not self.returns(node.body):
            self.error(
                "E0411",
                f"function `{node.name}` can reach its end without returning a value",
                node.name_span,
                f"it should return {sig.ret} on every path",
                "add a `return` at the end",
            )

    # ================= scopes =================

    def lookup_var(self, name: str) -> Type | None:
        for scope in reversed(self.scopes):
            if name in scope:
                return scope[name]
        return None

    def declare_var(self, name: str, t: Type, span: Span) -> None:
        if self.lookup_var(name) is not None or name in self.consts:
            self.error(
                "E0302",
                f"`{name}` is already defined",
                span,
                "a name in an inner block cannot reuse an outer name",
                "choose another name, or assign to the existing variable",
            )
            return
        self.scopes[-1][name] = t

    def visible_names(self) -> list[str]:
        local = [name for scope in self.scopes for name in scope]
        return [
            *local,
            *self.consts,
            *self.funcs,
            *self.structs,
            *self.enums,
            *BUILTIN_FUNCTIONS,
            *BUILTIN_VALUES,
        ]

    # ================= statements =================

    def check_statements(self, stmts: list[ast.Stmt]) -> None:
        for stmt in stmts:
            self.check_stmt(stmt)

    def check_block(self, stmts: list[ast.Stmt]) -> None:
        """A block opens a scope: names declared inside are not visible after it."""
        self.scopes.append({})
        self.check_statements(stmts)
        self.scopes.pop()

    def check_stmt(self, s: ast.Stmt) -> None:
        if isinstance(s, ast.ExprStmt):
            self.infer(s.expr, None)
        elif isinstance(s, ast.Assign):
            self.check_assign(s)
        elif isinstance(s, ast.AugAssign):
            self.check_aug_assign(s)
        elif isinstance(s, ast.Return):
            self.check_return(s)
        elif isinstance(s, ast.If):
            self.check_condition(s.cond)
            self.check_block(s.body)
            self.check_block(s.orelse)
        elif isinstance(s, ast.While):
            self.check_condition(s.cond)
            self.loop_depth += 1
            self.check_block(s.body)
            self.loop_depth -= 1
        elif isinstance(s, ast.For):
            self.check_for(s)
        elif isinstance(s, ast.Match):
            self.check_match(s)
        elif isinstance(s, ast.Comptime):
            self.check_block(s.body)
        elif isinstance(s, ast.Break | ast.Continue):
            if self.loop_depth == 0:
                word = "break" if isinstance(s, ast.Break) else "continue"
                self.error("E0305", f"`{word}` outside a loop", s.span, "there is no loop here")

    def check_condition(self, cond: ast.Expr) -> None:
        t = self.infer(cond, BOOL)
        if t != BOOL and not isinstance(t, ErrorT):
            self.error(
                "E0408",
                "condition must be a bool",
                cond.span,
                f"found {t}",
                "compare explicitly, for example `x != 0`",
            )

    def check_assign(self, s: ast.Assign) -> None:
        target = s.target
        if isinstance(target, ast.Name):
            self.check_name_assign(s, target)
            return
        # `xs[i] = v` and `p.x = v`: the target is read as an expression to find its type.
        target_type = self.infer(target, None)
        if isinstance(target, ast.Attribute) and isinstance(target.obj, ast.Name):
            if target.obj.id in self.enums and self.lookup_var(target.obj.id) is None:
                self.error("E0413", "cannot assign to an enum variant", target.span)
        self.check(s.value, target_type)

    def check_name_assign(self, s: ast.Assign, target: ast.Name) -> None:
        name = target.id
        existing = self.lookup_var(name)
        if s.annotation is not None:
            declared = self.resolve_type(s.annotation)
            self.check(s.value, declared)
            self.declare_var(name, declared, target.span)
            target.ty = declared
        elif existing is not None:
            self.check(s.value, existing)  # a reassignment keeps the type
            target.ty = existing
        elif name in self.consts:
            self.infer(s.value, None)
            self.error(
                "E0413",
                f"cannot assign to the constant `{name}`",
                target.span,
                "constants cannot be changed",
            )
        else:
            t = self.infer(s.value, None)
            if t == NONE:
                t = self.error(
                    "E0401",
                    "this expression has no value",
                    s.value.span,
                    "it returns None, so there is nothing to store",
                )
            self.scopes[-1][name] = t  # a new variable, visible to the end of this block
            target.ty = t

    def check_aug_assign(self, s: ast.AugAssign) -> None:
        target = s.target
        if isinstance(target, ast.Name):
            if target.id in self.consts and self.lookup_var(target.id) is None:
                self.error("E0413", f"cannot assign to the constant `{target.id}`", target.span)
                self.infer(s.value, None)
                return
        tt = self.infer(target, None)
        hint = tt if is_numeric(tt) else None
        vt = self.infer(s.value, hint)
        s.ty = tt
        if isinstance(tt, ErrorT) or isinstance(vt, ErrorT):
            return
        if vt != tt:
            self.mismatch(s.value, tt, vt)
            return
        self.operator_result(s, s.op, tt)

    def check_return(self, s: ast.Return) -> None:
        if s.value is None:
            if self.ret != NONE and not isinstance(self.ret, ErrorT):
                self.error(
                    "E0403",
                    "this `return` needs a value",
                    s.span,
                    f"the function returns {self.ret}",
                )
            return
        t = self.infer(s.value, self.ret)
        if isinstance(t, ErrorT) or isinstance(self.ret, ErrorT):
            return
        if self.ret == NONE:
            self.error(
                "E0403",
                "this function returns nothing",
                s.value.span,
                "it has no `->` return type",
                "add `-> type` to the function, or remove the value",
            )
        elif t != self.ret:
            self.error(
                "E0403",
                "mismatched return type",
                s.value.span,
                f"expected {self.ret}, found {t}",
                self.conversion_help(self.ret, t),
            )

    def check_for(self, s: ast.For) -> None:
        it = s.iterable
        if (
            isinstance(it, ast.Call)
            and isinstance(it.func, ast.Name)
            and it.func.id == "range"
            and self.lookup_var("range") is None
        ):
            var_type = self.range_type(it)
        else:
            t = self.infer(it, None)
            if isinstance(t, ListT | SetT):
                var_type = t.elem
            elif isinstance(t, DictT):
                var_type = t.key
            elif isinstance(t, ErrorT):
                var_type = ERROR
            else:
                var_type = self.error(
                    "E0407",
                    f"cannot loop over a value of type {t}",
                    it.span,
                    "a `for` loop needs a list, dict, set or `range(...)`",
                )
        if s.parallel:
            self.par_loops.append(ParLoop(s, {n for scope in self.scopes for n in scope}))
        self.scopes.append({})
        self.declare_var(s.var, var_type, s.var_span)
        self.loop_depth += 1
        self.check_statements(s.body)
        self.loop_depth -= 1
        self.scopes.pop()

    def range_type(self, call: ast.Call) -> Type:
        """The type of the loop variable for `range(...)`: one integer type for all arguments."""
        args = [a.value for a in call.args]
        if not 1 <= len(args) <= 3 or any(a.name for a in call.args):
            return self.error(
                "E0402",
                "`range` takes 1 to 3 arguments",
                call.span,
                "range(stop), range(start, stop) or range(start, stop, step)",
            )
        # An argument with a known type decides the type; plain literals adapt to it.
        anchor: Type | None = None
        for a in args:
            if not literal_like(a):
                anchor = self.infer(a, None)
                break
        if anchor is None:
            anchor = I64
        if isinstance(anchor, ErrorT):
            return ERROR
        if not is_int(anchor):
            return self.error("E0401", "`range` needs integers", args[0].span, f"found {anchor}")
        for a in args:
            if not literal_like(a) and a.ty is not None:
                t = a.ty
            else:
                t = self.infer(a, anchor)
            if t != anchor and not isinstance(t, ErrorT):
                self.mismatch(a, anchor, t)
        return anchor

    # ---- match ----

    def variants_of(self, t: Type) -> dict[str, list[Type]] | None:
        """The variants of an enum-like type: user enums, Option and Result."""
        if isinstance(t, EnumT):
            return self.enums[t.ename].variants
        if isinstance(t, OptionT):
            return {"Some": [t.elem], "Nothing": []}
        if isinstance(t, ResultT):
            return {"Ok": [t.ok], "Err": [t.err]}
        return None

    def check_match(self, s: ast.Match) -> None:
        subject = self.infer(s.subject, None)
        variants = self.variants_of(subject)
        covered: set[str] = set()
        catch_all = False
        bools: set[bool] = set()
        for case in s.cases:
            self.scopes.append({})
            kind = self.check_pattern(case.pattern, subject, variants)
            if kind == "all":
                catch_all = True
            elif kind is True or kind is False:
                bools.add(kind)
            elif kind is not None:
                covered.add(kind)
            self.check_statements(case.body)
            self.scopes.pop()
        if isinstance(subject, ErrorT) or catch_all:
            return
        if variants is not None:
            missing = [v for v in variants if v not in covered]
            if missing:
                # Suggest the exact cases to add, for example `case Rect(_, _):`.
                shown = [
                    v if not variants[v] else f"{v}({', '.join('_' for _ in variants[v])})"
                    for v in missing[:3]
                ]
                cases = " and ".join(f"`case {p}:`" for p in shown)
                self.error(
                    "E0405",
                    "non-exhaustive match",
                    s.subject.span,
                    "missing: " + ", ".join(missing),
                    f"add {cases}, or a `case _:`",
                )
        elif subject == BOOL:
            if bools != {True, False}:
                self.error(
                    "E0405",
                    "non-exhaustive match",
                    s.subject.span,
                    "a bool needs both True and False",
                    "add the missing case, or a `case _:`",
                )
        else:
            self.error(
                "E0405",
                "non-exhaustive match",
                s.subject.span,
                f"matching a {subject} needs a final `case _:`",
                "numbers and strings have too many values to list",
            )

    def check_pattern(
        self, pat: ast.Pattern, subject: Type, variants: dict[str, list[Type]] | None
    ) -> str | bool | None:
        """Check one pattern against the matched type and declare what it binds.

        Returns "all" for a pattern that matches everything, a variant name for a variant
        pattern, True or False for a bool literal, and None for anything else."""
        bad = isinstance(subject, ErrorT)
        if isinstance(pat, ast.WildcardPat):
            return "all"
        if isinstance(pat, ast.NamePat):
            if variants is not None and pat.name in variants:
                if variants[pat.name]:
                    self.error(
                        "E0412",
                        f"variant `{pat.name}` carries {len(variants[pat.name])} value(s)",
                        pat.span,
                        "this pattern ignores them",
                        f"write `{pat.name}({', '.join('_' for _ in variants[pat.name])})`",
                    )
                return pat.name
            self.declare_var(pat.name, subject, pat.span)  # binds the whole value
            return "all"
        if isinstance(pat, ast.LiteralPat):
            lit = pat.value
            t = self.infer(lit, subject if not bad else None)
            if not bad and not isinstance(t, ErrorT) and t != subject:
                self.error(
                    "E0412",
                    "pattern does not fit the matched value",
                    pat.span,
                    f"expected {subject}, found {t}",
                )
            if isinstance(lit, ast.BoolLit):
                return lit.value
            return None
        assert isinstance(pat, ast.VariantPat)
        if bad:
            return None
        if variants is None:
            self.error(
                "E0412",
                "pattern does not fit the matched value",
                pat.span,
                f"a {subject} has no variants",
            )
            return None
        if pat.enum is not None:
            expected_enum = subject.ename if isinstance(subject, EnumT) else None
            if pat.enum != expected_enum:
                self.error(
                    "E0412",
                    "pattern does not fit the matched value",
                    pat.span,
                    f"expected {expected_enum or subject}, found {pat.enum}",
                )
                return None
        if pat.variant not in variants:
            guess = suggest(pat.variant, variants)
            self.error(
                "E0404",
                f"no variant `{pat.variant}` in {subject}",
                pat.span,
                help=f"did you mean `{guess}`?" if guess else "",
            )
            return None
        payload = variants[pat.variant]
        if len(pat.bindings) != len(payload):
            self.error(
                "E0412",
                f"variant `{pat.variant}` carries {len(payload)} value(s)",
                pat.span,
                f"this pattern has {len(pat.bindings)}",
            )
            return pat.variant
        for name, ptype in zip(pat.bindings, payload, strict=True):
            if name is not None:
                self.declare_var(name, ptype, pat.span)
        return pat.variant

    # ---- "does every path return?" ----

    def returns(self, stmts: list[ast.Stmt]) -> bool:
        return any(self.stmt_returns(s) for s in stmts)

    def stmt_returns(self, s: ast.Stmt) -> bool:
        if isinstance(s, ast.Return):
            return True
        if isinstance(s, ast.If):
            return bool(s.orelse) and self.returns(s.body) and self.returns(s.orelse)
        if isinstance(s, ast.Match):
            # Judged on the arms only. A missing case is reported as E0405 on its own, so it
            # is not reported a second time as a missing return.
            return bool(s.cases) and all(self.returns(c.body) for c in s.cases)
        if isinstance(s, ast.Comptime):
            return self.returns(s.body)
        return False

    # ================= expressions =================

    def check(self, e: ast.Expr, expected: Type) -> Type:
        """Infer `e` where `expected` is required, and report E0401 if it is something else."""
        t = self.infer(e, expected)
        if isinstance(t, ErrorT) or isinstance(expected, ErrorT) or t == expected:
            return t
        self.mismatch(e, expected, t)
        return ERROR

    def mismatch(self, e: ast.Node, expected: Type, found: Type) -> None:
        self.error(
            "E0401",
            "mismatched types",
            e.span,
            f"expected {expected}, found {found}",
            self.conversion_help(expected, found),
        )

    def conversion_help(self, expected: Type, found: Type) -> str:
        if is_numeric(expected) and is_numeric(found):
            return f"convert explicitly, for example `{expected}(x)`"
        if expected == STR and (is_numeric(found) or found == BOOL):
            return "turn the value into text with `str(x)`"
        return ""

    def infer(self, e: ast.Expr, expected: Type | None) -> Type:
        """The type of `e`, also stored in `e.ty`. `expected` is only a hint (see module doc)."""
        if isinstance(e, ast.IntLit):
            t = self.infer_int(e, expected, negated=False)
        elif isinstance(e, ast.FloatLit):
            t = self.infer_float(e, expected)
        elif isinstance(e, ast.StrLit):
            t = STR
        elif isinstance(e, ast.BoolLit):
            t = BOOL
        elif isinstance(e, ast.NoneLit):
            t = NONE
        elif isinstance(e, ast.Name):
            t = self.infer_name(e, expected)
        elif isinstance(e, ast.ListLit):
            t = self.infer_list(e, expected)
        elif isinstance(e, ast.Unary):
            t = self.infer_unary(e, expected)
        elif isinstance(e, ast.Binary):
            t = self.infer_binary(e, expected)
        elif isinstance(e, ast.Ternary):
            t = self.infer_ternary(e, expected)
        elif isinstance(e, ast.Call):
            t = self.infer_call(e, expected)
        elif isinstance(e, ast.Index):
            t = self.infer_index(e)
        elif isinstance(e, ast.Attribute):
            t = self.infer_attribute(e)
        else:  # pragma: no cover - every node class is handled above
            raise AssertionError(f"unhandled expression {type(e).__name__}")
        e.ty = t
        return t

    # ---- literals ----

    def infer_int(self, e: ast.IntLit, expected: Type | None, negated: bool) -> Type:
        if e.suffix:
            t: Type = PRIMITIVES[e.suffix]
        elif expected is not None and is_numeric(expected):
            t = expected  # an integer literal can be any number type; a float type too
        else:
            t = I64
        if is_int(t):
            value = -e.value if negated else e.value
            low, high = INT_RANGES[t]  # type: ignore[index]
            if not low <= value <= high:
                return self.error(
                    "E0410",
                    "literal out of range",
                    e.span,
                    f"{value} does not fit in {t} ({low} to {high})",
                )
        return t

    def infer_float(self, e: ast.FloatLit, expected: Type | None) -> Type:
        if e.suffix:
            return PRIMITIVES[e.suffix]
        if expected is not None and is_float(expected):
            return expected
        return F64  # a float literal never becomes an integer type

    # ---- names ----

    def infer_name(self, e: ast.Name, expected: Type | None) -> Type:
        name = e.id
        local = self.lookup_var(name)
        if local is not None:
            return local
        if name in self.consts:
            return self.consts[name]
        if name == "Nothing":
            if isinstance(expected, OptionT | ErrorT):
                return expected if isinstance(expected, OptionT) else ERROR
            return self.error(
                "E0406",
                "cannot infer the type of `Nothing`",
                e.span,
                "it could be an Option of anything",
                "give the variable a type, for example `x: Option[i64] = Nothing`",
            )
        if name in self.funcs or name in BUILTIN_FUNCTIONS:
            return self.error(
                "E0401",
                f"`{name}` is a function, not a value",
                e.span,
                "functions can only be called, piped into or passed to `grad`",
                f"call it: `{name}(...)`",
            )
        if name in self.structs or name in self.enums:
            return self.error(
                "E0401", f"`{name}` is a type, not a value", e.span, "use it to build a value"
            )
        guess = suggest(name, self.visible_names())
        return self.error(
            "E0301",
            f"cannot find `{name}`",
            e.span,
            "not defined in this scope",
            f"did you mean `{guess}`?" if guess else "",
        )

    def infer_list(self, e: ast.ListLit, expected: Type | None) -> Type:
        if isinstance(expected, ErrorT):  # the annotation was already reported
            for item in e.items:
                self.infer(item, None)
            return ERROR
        if isinstance(expected, ListT):
            for item in e.items:
                self.check(item, expected.elem)
            return expected
        if not e.items:
            return self.error(
                "E0406",
                "cannot infer the type of an empty list",
                e.span,
                "it could hold anything",
                "give the variable a type, for example `xs: list[i64] = []`",
            )
        first = self.infer(e.items[0], None)
        for item in e.items[1:]:
            if not isinstance(first, ErrorT):
                self.check(item, first)
        return ERROR if isinstance(first, ErrorT) else ListT(first)

    # ---- operators ----

    def infer_unary(self, e: ast.Unary, expected: Type | None) -> Type:
        hint = expected if expected is not None and is_numeric(expected) else None
        if e.op == "not":
            t = self.infer(e.operand, BOOL)
            if t != BOOL and not isinstance(t, ErrorT):
                return self.error("E0408", "`not` needs a bool", e.operand.span, f"found {t}")
            return BOOL if t == BOOL else ERROR
        if e.op == "-" and isinstance(e.operand, ast.IntLit):
            t = self.infer_int(e.operand, hint, negated=True)  # so that -128i8 fits
            e.operand.ty = t
        else:
            t = self.infer(e.operand, hint)
        if isinstance(t, ErrorT):
            return ERROR
        if e.op == "-":
            if not is_numeric(t) or (is_int(t) and t not in SIGNED_TYPES):
                return self.error(
                    "E0407",
                    f"cannot negate a value of type {t}",
                    e.operand.span,
                    "unary `-` needs a signed integer or a float",
                )
            return t
        if not is_int(t):  # "~"
            return self.error("E0407", f"`~` needs an integer, found {t}", e.operand.span)
        return t

    def operand_types(
        self, left: ast.Expr, right: ast.Expr, hint: Type | None
    ) -> tuple[Type, Type]:
        """Type both operands. A plain literal adapts to the type of the other side."""
        if literal_like(left) and not literal_like(right):
            rt = self.infer(right, hint)
            lt = self.infer(left, rt if is_numeric(rt) else hint)
        else:
            lt = self.infer(left, hint)
            rt = self.infer(right, lt if is_numeric(lt) else None)
        return lt, rt

    def infer_binary(self, e: ast.Binary, expected: Type | None) -> Type:
        op = e.op
        if op in ("and", "or"):
            for side in (e.left, e.right):
                t = self.infer(side, BOOL)
                if t != BOOL and not isinstance(t, ErrorT):
                    self.error("E0408", f"`{op}` needs bool operands", side.span, f"found {t}")
            return BOOL
        numeric_expected = expected if expected is not None and is_numeric(expected) else None
        hint = numeric_expected if op in ARITHMETIC or op in BITWISE else None
        lt, rt = self.operand_types(e.left, e.right, hint)
        if isinstance(lt, ErrorT) or isinstance(rt, ErrorT):
            return ERROR
        if isinstance(lt, TensorT) or isinstance(rt, TensorT):
            return self.tensor_binary(e, lt, rt)
        if lt != rt:
            self.mismatch(e.right, lt, rt)
            return ERROR
        return self.operator_result(e, op, lt)

    def operator_result(self, node: ast.Node, op: str, t: Type) -> Type:
        """The result type of `t op t`, or E0407 if the operator is not defined for `t`."""
        if op in EQUALITY:
            ok = is_numeric(t) or t in (BOOL, STR)
            result: Type = BOOL
        elif op in ORDERING:
            ok = is_numeric(t) or t == STR
            result = BOOL
        elif op == "+":
            ok, result = is_numeric(t) or t == STR, t
        elif op in ("-", "*", "**", "//", "%"):
            ok, result = is_numeric(t), t
        elif op == "/":
            ok, result = is_float(t), t
        elif op in BITWISE:
            ok, result = is_int(t), t
        else:  # "@"
            return self.error(
                "E0407",
                "`@` is only defined for tensors",
                node.span,
                f"found {t}",
                "use loops, or Tensor types",
            )
        if ok:
            return result
        help = ""
        if op == "/" and is_int(t):
            help = "use `//` for integer division, or convert with f64(x) first"
        return self.error(
            "E0407", f"`{op}` is not defined for {t}", node.span, f"operands are {t}", help
        )

    def tensor_binary(self, e: ast.Binary, lt: Type, rt: Type) -> Type:
        if e.op not in ("+", "-", "*", "/", "@"):
            return self.error(
                "E0407", f"`{e.op}` is not defined for tensors", e.span, f"{lt} and {rt}"
            )
        if not isinstance(lt, TensorT) or not isinstance(rt, TensorT):
            self.mismatch(e.right, lt, rt)
            return ERROR
        if lt.dtype != rt.dtype:
            self.mismatch(e.right, lt, rt)
            return ERROR
        if e.op != "@":  # element-wise: the result has the shape with more dimensions
            return lt if len(lt.dims) >= len(rt.dims) else rt
        if len(lt.dims) != 2 or len(rt.dims) != 2:
            return self.error("E0407", "`@` needs two-dimensional tensors", e.span, f"{lt} @ {rt}")
        if lt.dims[1] != rt.dims[0]:
            return self.error(
                "E0401",
                "tensor shapes do not match for `@`",
                e.right.span,
                f"inner dimensions are {lt.dims[1]} and {rt.dims[0]}",
            )
        return TensorT(lt.dtype, (lt.dims[0], rt.dims[1]))

    def infer_ternary(self, e: ast.Ternary, expected: Type | None) -> Type:
        self.check_condition(e.cond)
        if literal_like(e.then) and not literal_like(e.otherwise):
            ot = self.infer(e.otherwise, expected)
            tt = self.infer(e.then, ot if is_numeric(ot) else expected)
        else:
            tt = self.infer(e.then, expected)
            ot = self.infer(e.otherwise, tt if not isinstance(tt, ErrorT) else expected)
        if isinstance(tt, ErrorT) or isinstance(ot, ErrorT):
            return ERROR
        if tt != ot:
            self.mismatch(e.otherwise, tt, ot)
            return ERROR
        return tt

    # ---- index and attribute ----

    def infer_index(self, e: ast.Index) -> Type:
        ot = self.infer(e.obj, None)
        if isinstance(ot, DictT):
            kt = self.infer(e.index, ot.key)
            if isinstance(kt, ErrorT):
                return ERROR
            if kt != ot.key:
                self.mismatch(e.index, ot.key, kt)
                return ERROR
            return ot.val
        it = self.infer(e.index, None)
        if isinstance(ot, ErrorT) or isinstance(it, ErrorT):
            return ERROR
        if not isinstance(ot, ListT):
            return self.error(
                "E0407", f"cannot index a value of type {ot}", e.obj.span, "only lists have items"
            )
        if not is_int(it):
            return self.error("E0401", "an index must be an integer", e.index.span, f"found {it}")
        return ot.elem

    def enum_namespace(self, e: ast.Expr) -> EnumInfo | None:
        """If `e` is the bare name of an enum (so `e.Variant` is a variant), that enum."""
        if isinstance(e, ast.Name) and self.lookup_var(e.id) is None:
            return self.enums.get(e.id)
        return None

    def infer_attribute(self, e: ast.Attribute) -> Type:
        enum = self.enum_namespace(e.obj)
        if enum is not None:
            payload = enum.variants.get(e.name)
            if payload is None:
                return self.unknown_variant(enum, e.name, e.name_span)
            if payload:
                return self.error(
                    "E0401",
                    f"variant `{e.name}` needs {len(payload)} value(s)",
                    e.span,
                    help=f"write `{enum.name}.{e.name}(...)`",
                )
            return EnumT(enum.name)
        ot = self.infer(e.obj, None)
        if isinstance(ot, ErrorT):
            return ERROR
        if isinstance(ot, StructT):
            info = self.structs[ot.sname]
            if e.name in info.fields:
                return info.fields[e.name]
            if e.name in info.methods:
                return self.error(
                    "E0404",
                    f"`{e.name}` is a method",
                    e.name_span,
                    "methods must be called",
                    f"write `.{e.name}(...)`",
                )
            guess = suggest(e.name, [*info.fields, *info.methods])
            return self.error(
                "E0404",
                f"`{ot}` has no field `{e.name}`",
                e.name_span,
                help=f"did you mean `{guess}`?" if guess else "",
            )
        return self.error("E0404", f"a value of type {ot} has no field `{e.name}`", e.name_span)

    def unknown_variant(self, enum: EnumInfo, name: str, span: Span) -> Type:
        guess = suggest(name, enum.variants)
        return self.error(
            "E0404",
            f"enum `{enum.name}` has no variant `{name}`",
            span,
            help=f"did you mean `{guess}`?" if guess else "",
        )

    # ---- calls ----

    def infer_call(self, e: ast.Call, expected: Type | None) -> Type:
        func = e.func
        if isinstance(func, ast.Name) and self.lookup_var(func.id) is None:
            name = func.id
            if name in self.funcs:
                sig = self.funcs[name]
                return self.call_signature(e, sig.params, sig.ret, name)
            if name in self.structs:
                return self.construct(e, self.structs[name])
            if name in BUILTIN_FUNCTIONS:
                return self.builtin(e, name, expected)
            if name in INTRINSICS:
                params, ret = INTRINSICS[name]
                return self.call_signature(e, params, ret, name)
            if name in self.enums:
                return self.error(
                    "E0409",
                    f"`{name}` is an enum, not a function",
                    func.span,
                    help=f"build a value with `{name}.Variant(...)`",
                )
            # Reports E0301 with a suggestion for an unknown name. A constant is a name too, and
            # calling it is E0409 (found while porting the checker to Rust: it used to pass).
            t = self.infer_name(func, None)
            if isinstance(t, ErrorT):
                return ERROR
            self.infer_args(e)
            return self.error("E0409", f"a value of type {t} is not callable", func.span)
        if isinstance(func, ast.Attribute):
            return self.call_attribute(e, func)
        ft = self.infer(func, None)
        if isinstance(ft, ErrorT):
            self.infer_args(e)
            return ERROR
        if isinstance(ft, FuncT):
            return self.call_signature(e, list(ft.params), ft.ret, "this function")
        self.infer_args(e)
        return self.error("E0409", f"a value of type {ft} is not callable", func.span)

    def infer_args(self, e: ast.Call) -> None:
        """Type the arguments of a call whose callee already had an error."""
        for a in e.args:
            self.infer(a.value, None)

    def positional_only(self, e: ast.Call, what: str) -> bool:
        for a in e.args:
            if a.name is not None:
                self.error(
                    "E0402",
                    f"{what} does not take keyword arguments",
                    a.span,
                    "keyword arguments only work when building a struct",
                )
                return False
        return True

    def call_signature(self, e: ast.Call, params: list[Type], ret: Type, what: str) -> Type:
        if not self.positional_only(e, f"`{what}`"):
            self.infer_args(e)
            return ret
        if len(e.args) != len(params):
            self.infer_args(e)
            self.error(
                "E0402",
                f"`{what}` takes {len(params)} argument{'s' if len(params) != 1 else ''}",
                e.span,
                f"{len(e.args)} given",
            )
            return ret  # keep the declared type, so one mistake does not cause more errors
        for arg, ptype in zip(e.args, params, strict=True):
            self.check(arg.value, ptype)
        return ret

    def construct(self, e: ast.Call, info: StructInfo) -> Type:
        errors_before = len(self.errors)
        given: dict[str, ast.Arg] = {}
        names = list(info.fields)
        seen_keyword = False
        for i, arg in enumerate(e.args):
            if arg.name is None:
                if seen_keyword:
                    self.error("E0402", "positional argument after a keyword argument", arg.span)
                elif i >= len(names):
                    self.error(
                        "E0402",
                        f"`{info.name}` has {len(names)} field{'s' if len(names) != 1 else ''}",
                        arg.span,
                        "this is one value too many",
                    )
                    self.infer(arg.value, None)
                else:
                    given[names[i]] = arg
                continue
            seen_keyword = True
            if arg.name not in info.fields:
                guess = suggest(arg.name, names)
                self.error(
                    "E0404",
                    f"`{info.name}` has no field `{arg.name}`",
                    arg.span,
                    help=f"did you mean `{guess}`?" if guess else "",
                )
                self.infer(arg.value, None)
            elif arg.name in given:
                self.error("E0402", f"field `{arg.name}` is given twice", arg.span)
            else:
                given[arg.name] = arg
        for name, arg in given.items():
            self.check(arg.value, info.fields[name])
        missing = [n for n in names if n not in given and n not in info.defaults]
        if missing and len(self.errors) == errors_before:  # not on top of other errors
            self.error(
                "E0414",
                f"missing field{'s' if len(missing) != 1 else ''} in `{info.name}`",
                e.span,
                "missing: " + ", ".join(missing),
            )
        return StructT(info.name)

    def call_attribute(self, e: ast.Call, func: ast.Attribute) -> Type:
        enum = self.enum_namespace(func.obj)
        if enum is not None:  # Shape.Circle(1.0)
            payload = enum.variants.get(func.name)
            if payload is None:
                self.infer_args(e)
                return self.unknown_variant(enum, func.name, func.name_span)
            if not payload:
                self.infer_args(e)
                return self.error(
                    "E0402", f"variant `{func.name}` takes no values", e.span, "remove the ( )"
                )
            self.call_signature(e, payload, NONE, f"{enum.name}.{func.name}")
            return EnumT(enum.name)
        ot = self.infer(func.obj, None)
        if isinstance(ot, ErrorT):
            self.infer_args(e)
            return ERROR
        if isinstance(ot, StructT):
            info = self.structs[ot.sname]
            method = info.methods.get(func.name)
            if method is None:
                self.infer_args(e)
                guess = suggest(func.name, [*info.methods, *info.fields])
                return self.error(
                    "E0404",
                    f"`{ot}` has no method `{func.name}`",
                    func.name_span,
                    help=f"did you mean `{guess}`?" if guess else "",
                )
            return self.call_signature(e, method.params, method.ret, f"{ot}.{func.name}")
        if isinstance(ot, ListT) and func.name in LIST_METHODS:
            return self.list_method(e, ot, func)
        if isinstance(ot, DictT) and func.name in DICT_METHODS:
            return self.map_method(e, ot, func)
        if isinstance(ot, SetT) and func.name in SET_METHODS:
            return self.map_method(e, ot, func)
        self.infer_args(e)
        return self.error(
            "E0404", f"a value of type {ot} has no method `{func.name}`", func.name_span
        )

    def map_method(self, e: ast.Call, mt: DictT | SetT, func: ast.Attribute) -> Type:
        """Methods of dict[K, V] and set[T] (P3-M5)."""
        if isinstance(mt, DictT):
            k, v = mt.key, mt.val
            params, ret = {
                "get": ([k], OptionT(v)),
                "get_or": ([k, v], v),
                "contains": ([k], BOOL),
                "remove": ([k], BOOL),
                "keys": ([], ListT(k)),
                "values": ([], ListT(v)),
                "clear": ([], NONE),
                "copy": ([], mt),
            }[func.name]
        else:
            t = mt.elem
            params, ret = {
                "add": ([t], NONE),
                "contains": ([t], BOOL),
                "remove": ([t], BOOL),
                "items": ([], ListT(t)),
                "clear": ([], NONE),
                "copy": ([], mt),
            }[func.name]
        self.call_signature(e, params, ret, func.name)
        return ret

    def list_method(self, e: ast.Call, lt: ListT, func: ast.Attribute) -> Type:
        """`xs.append(v)`, `xs.pop()`, `xs.sort()` ... (std.list, P3-M5)."""
        name, elem = func.name, lt.elem
        need = None
        if name in ("remove", "index", "contains") and not (
            is_numeric(elem) or elem in (BOOL, STR)
        ):
            need = "items that can be compared with `==`"
        if name == "sort" and not (is_numeric(elem) or elem == STR):
            need = "items that have an order"
        if need is not None:
            self.infer_args(e)
            return self.error(
                "E0407", f"`{name}` needs {need}", func.name_span, f"the items are {elem}"
            )
        params, ret = {
            "append": ([elem], NONE),
            "pop": ([], elem),
            "insert": ([I64, elem], NONE),
            "remove": ([elem], BOOL),
            "index": ([elem], I64),
            "contains": ([elem], BOOL),
            "sort": ([], NONE),
            "reverse": ([], NONE),
            "clear": ([], NONE),
            "extend": ([lt], NONE),
            "copy": ([], lt),
        }[name]
        self.call_signature(e, params, ret, name)
        return ret

    # ---- built-in functions ----

    def builtin(self, e: ast.Call, name: str, expected: Type | None) -> Type:
        if not self.positional_only(e, f"`{name}`"):
            self.infer_args(e)
            return ERROR
        args = [a.value for a in e.args]

        def arity(n: int) -> bool:
            if len(args) != n:
                self.infer_args(e)
                self.error(
                    "E0402",
                    f"`{name}` takes {n} argument{'s' if n != 1 else ''}",
                    e.span,
                    f"{len(args)} given",
                )
                return False
            return True

        if name in ("dict", "set"):
            if not arity(0):
                return ERROR
            want = DictT if name == "dict" else SetT
            if isinstance(expected, want):
                return expected
            if isinstance(expected, ErrorT):
                return ERROR
            example = "m: dict[str, i64] = dict()" if name == "dict" else "s: set[i64] = set()"
            return self.error(
                "E0406",
                f"cannot infer the type of `{name}()`",
                e.span,
                "it could hold anything",
                f"give the variable a type, for example `{example}`",
            )
        if name == "print":
            for a in args:
                t = self.infer(a, None)
                if isinstance(t, FuncT):
                    self.error("E0401", "cannot print a function", a.span)
            return NONE
        if name == "range":
            self.infer_args(e)
            return self.error(
                "E0409",
                "`range` can only be used in a `for` loop",
                e.span,
                "write `for i in range(n):`",
            )
        if name == "grad":
            return self.builtin_grad(e, args) if arity(1) else ERROR
        if name in ("Some", "Ok", "Err"):
            return self.builtin_wrapper(e, name, args, expected) if arity(1) else ERROR
        if name in ("min", "max"):
            return self.builtin_min_max(e, name, args, expected) if arity(2) else ERROR
        if not arity(1):
            return ERROR
        arg = args[0]
        if name == "str":
            self.infer(arg, None)
            return STR
        if name == "len":
            t = self.infer(arg, None)
            if isinstance(t, ErrorT):
                return ERROR
            if not isinstance(t, ListT | DictT | SetT) and t != STR:
                return self.error(
                    "E0401", f"`len` needs a list, dict, set or str, found {t}", arg.span
                )
            return I64
        if name == "abs":
            t = self.infer(arg, expected if expected is not None and is_numeric(expected) else None)
            if isinstance(t, ErrorT):
                return ERROR
            if not is_numeric(t):
                return self.error("E0401", f"`abs` needs a number, found {t}", arg.span)
            return t
        if name == "sqrt":
            hint = expected if expected is not None and is_float(expected) else None
            if hint is None and literal_like(arg):
                hint = F64
            t = self.infer(arg, hint)
            if isinstance(t, ErrorT):
                return ERROR
            if not is_float(t):
                return self.error(
                    "E0401",
                    f"`sqrt` needs a float, found {t}",
                    arg.span,
                    help="convert with f64(x)" if is_int(t) else "",
                )
            return t
        # the numeric conversions i8(x) ... f64(x), int(x), float(x)
        t = self.infer(arg, None)
        if isinstance(t, ErrorT):
            return PRIMITIVES[name]
        if not is_numeric(t):
            self.error("E0401", f"cannot convert a {t} to {name}", arg.span)
        return PRIMITIVES[name]

    def builtin_min_max(
        self, e: ast.Call, name: str, args: list[ast.Expr], expected: Type | None
    ) -> Type:
        hint = expected if expected is not None and is_numeric(expected) else None
        lt, rt = self.operand_types(args[0], args[1], hint)
        if isinstance(lt, ErrorT) or isinstance(rt, ErrorT):
            return ERROR
        if lt != rt:
            self.mismatch(args[1], lt, rt)
            return ERROR
        if not is_numeric(lt):
            return self.error("E0401", f"`{name}` needs numbers, found {lt}", e.span)
        return lt

    def builtin_grad(self, e: ast.Call, args: list[ast.Expr]) -> Type:
        arg = args[0]
        if isinstance(arg, ast.Name) and self.lookup_var(arg.id) is None and arg.id in self.funcs:
            sig = self.funcs[arg.id]
            ft = FuncT(tuple(sig.params), sig.ret)
            arg.ty = ft
            return ft
        t = self.infer(arg, None)
        if isinstance(t, FuncT):
            return t
        if not isinstance(t, ErrorT):
            self.error("E0401", "`grad` needs a function", arg.span, f"found {t}")
        return ERROR

    def builtin_wrapper(
        self, e: ast.Call, name: str, args: list[ast.Expr], expected: Type | None
    ) -> Type:
        arg = args[0]
        if name == "Some":
            if isinstance(expected, OptionT):
                self.check(arg, expected.elem)
                return expected
            t = self.infer(arg, None)
            return ERROR if isinstance(t, ErrorT) else OptionT(t)
        # Ok and Err only know one half of a Result: the expected type has to supply the other.
        if isinstance(expected, ErrorT):
            self.infer(arg, None)
            return ERROR
        if isinstance(expected, ResultT):
            self.check(arg, expected.ok if name == "Ok" else expected.err)
            return expected
        self.infer(arg, None)
        return self.error(
            "E0406",
            f"cannot infer the full type of this `{name}(...)`",
            e.span,
            "a Result needs both an ok type and an error type",
            "give the variable or return type a type, for example `Result[i64, str]`",
        )
