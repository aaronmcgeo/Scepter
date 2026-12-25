"""The `par for` race checker (DQ-38, P3-M7): E0415 "possible data race", E0416.

Runs after type checking (it reads the types the checker stored in `e.ty`). The rule: iterations of
a `par for` run at the same time, so a body may write only to variables declared in the body and to
`out[i]`, where `out` is a list declared outside and `i` is the loop variable. Everything else that
another iteration could see is rejected:

- assigning to a variable declared outside the loop, or to the loop variable;
- writing a field, an item or calling a changing method (`append`, `add` ...) on data that may be
  reachable from outside: a value is "tainted" when it was computed from an outer variable (`row =
  grid[i]` is tainted; `x = len(grid)` too, harmlessly, since an int cannot be written through);
- calling a function that changes one of its parameters (summaries below) with tainted data;
- reading a list that the body writes (`out[i] = ...`) in any way but `out[i]` or `len(out)`:
  another iteration may be writing the item (`out[i] = out[i - 1]`). Two names for one
  list are caught when the loop starts: the compiled program then runs it on one thread;
- input and output (`print`, files, stdin), whose order would depend on scheduling;
- constants: writing to data reachable from one.

`return` and `break` (of the `par for` itself) are E0416. The analysis is conservative: it may
reject a program that is in fact safe (`tmp = [row]`, then `tmp.append(x)`), never a racy one.

Function summaries: for each function, whether it does input/output (or writes a constant's data),
and which parameters it may change (directly or through calls), found by running the same analysis
with one parameter as the only tainted name, repeated until nothing changes (recursion).

The Rust checker (compiler/scepter-sema/src/race.rs) is a line-by-line port: same order of walking,
same messages.
"""

from __future__ import annotations

from dataclasses import dataclass, field

from . import ast
from .diagnostics import Diagnostic
from .source import Span
from .types import DictT, ListT, SetT, StructT

LIST_WRITES = frozenset({"append", "pop", "insert", "remove", "sort", "reverse", "clear", "extend"})
MAP_WRITES = frozenset({"add", "remove", "clear"})
IO_INTRINSICS = frozenset(
    {
        "__read_line",
        "__stdin_eof",
        "__eprint",
        "__write",
        "__set_threads",
        "__tune",
        "__file_read",
        "__file_write",
        "__file_exists",
        "__file_remove",
        "__io_error",
    }
)

RACE = "possible data race"
RACE_HELP = (
    "in a `par for` body, assign only to variables declared in the body and to `out[i]`, "
    "where `i` is the loop variable"
)
NOT_ALLOWED = "not allowed in a `par for` body"
NOT_ALLOWED_HELP = "store each iteration's result in `out[i]` and use it after the loop"


@dataclass
class Summary:
    io: bool = False
    muts: set[int] = field(default_factory=set)


@dataclass
class Func:
    """A function or method: its parameter names (`self` first) and body."""

    params: list[str]
    body: list[ast.Stmt]


@dataclass
class ParLoop:
    stmt: ast.For
    outer: set[str]  # the local variables visible where the loop starts


def names_in(e: ast.Expr) -> list[str]:
    """Every name read in `e`."""
    out: list[str] = []

    def go(x: ast.Expr) -> None:
        if isinstance(x, ast.Name):
            out.append(x.id)
        elif isinstance(x, ast.ListLit):
            for i in x.items:
                go(i)
        elif isinstance(x, ast.Unary):
            go(x.operand)
        elif isinstance(x, ast.Binary):
            go(x.left)
            go(x.right)
        elif isinstance(x, ast.Ternary):
            go(x.then)
            go(x.cond)
            go(x.otherwise)
        elif isinstance(x, ast.Call):
            go(x.func)
            for a in x.args:
                go(a.value)
        elif isinstance(x, ast.Index):
            go(x.obj)
            go(x.index)
        elif isinstance(x, ast.Attribute):
            go(x.obj)

    go(e)
    return out


def is_range(e: ast.Expr) -> bool:
    return isinstance(e, ast.Call) and isinstance(e.func, ast.Name) and e.func.id == "range"


def pattern_names(p: ast.Pattern) -> list[str]:
    if isinstance(p, ast.NamePat):
        return [p.name]
    if isinstance(p, ast.VariantPat):
        return [b for b in p.bindings if b is not None]
    return []


class Analysis:
    """One run over a body: in a `par for` (`loop_var` set) it reports errors; for a function
    summary it records whether the tainted parameter is changed and whether there is I/O."""

    def __init__(
        self,
        checker: RaceChecker,
        seeds: set[str],
        loop_var: str | None,
    ) -> None:
        self.c = checker
        self.seeds = seeds
        self.loop_var = loop_var
        self.par = loop_var is not None
        self.tainted = set(seeds)
        self.io = False
        self.shared = False  # summary mode: the tainted parameter is changed
        self.errors: list[Diagnostic] = []
        self.slots: set[str] = set()  # the outer lists written as `out[i]`

    # ---- taint ----

    def taint(self, stmts: list[ast.Stmt]) -> None:
        changed = True
        while changed:
            before = len(self.tainted)
            self.taint_block(stmts)
            changed = len(self.tainted) != before

    def mentions(self, e: ast.Expr) -> bool:
        return any(n in self.tainted for n in names_in(e))

    def taint_block(self, stmts: list[ast.Stmt]) -> None:
        for s in stmts:
            if isinstance(s, ast.Assign | ast.AugAssign):
                if isinstance(s.target, ast.Name) and self.mentions(s.value):
                    self.tainted.add(s.target.id)
            elif isinstance(s, ast.If):
                self.taint_block(s.body)
                self.taint_block(s.orelse)
            elif isinstance(s, ast.While):
                self.taint_block(s.body)
            elif isinstance(s, ast.For):
                if s.parallel and self.par:
                    continue  # checked as a loop of its own
                if not is_range(s.iterable) and self.mentions(s.iterable):
                    self.tainted.add(s.var)
                self.taint_block(s.body)
            elif isinstance(s, ast.Match):
                for case in s.cases:
                    if self.mentions(s.subject):
                        self.tainted.update(pattern_names(case.pattern))
                    self.taint_block(case.body)
            elif isinstance(s, ast.Comptime):
                self.taint_block(s.body)

    # ---- the lists the loop writes ----

    def is_slot(self, e: ast.Expr) -> bool:
        """Is `e` an outer list at the loop variable, `out[i]`?"""
        return (
            self.par
            and isinstance(e, ast.Index)
            and isinstance(e.obj, ast.Name)
            and e.obj.id in self.seeds
            and isinstance(e.obj.ty, ListT)
            and isinstance(e.index, ast.Name)
            and e.index.id == self.loop_var
        )

    def find_slots(self, stmts: list[ast.Stmt]) -> None:
        for s in stmts:
            if isinstance(s, ast.Assign | ast.AugAssign):
                if self.is_slot(s.target):
                    self.slots.add(s.target.obj.id)
            elif isinstance(s, ast.If):
                self.find_slots(s.body)
                self.find_slots(s.orelse)
            elif isinstance(s, ast.While | ast.For | ast.Comptime):
                self.find_slots(s.body)
            elif isinstance(s, ast.Match):
                for case in s.cases:
                    self.find_slots(case.body)

    # ---- events ----

    def report(self, code: str, span: Span, label: str) -> None:
        if self.par:
            title, help_ = (RACE, RACE_HELP) if code == "E0415" else (NOT_ALLOWED, NOT_ALLOWED_HELP)
            self.errors.append(Diagnostic(code, title, span, label, help_))

    def is_const(self, e: ast.Expr) -> bool:
        return any(n in self.c.consts for n in names_in(e))

    def write(self, root: ast.Expr, span: Span, label: str) -> None:
        """A write through `root` (a field, an item, a changing method, a changing call)."""
        if self.is_const(root):
            self.io = True
            self.report("E0415", span, label)
        elif self.mentions(root):
            self.shared = True
            self.report("E0415", span, label)

    def input_output(self, span: Span) -> None:
        self.io = True
        self.report("E0415", span, "input and output cannot run in parallel")

    # ---- the walk ----

    def block(self, stmts: list[ast.Stmt], depth: int) -> None:
        for s in stmts:
            self.stmt(s, depth)

    def stmt(self, s: ast.Stmt, depth: int) -> None:
        if isinstance(s, ast.ExprStmt):
            self.expr(s.expr)
        elif isinstance(s, ast.Assign | ast.AugAssign):
            self.expr(s.value)
            self.assign_target(s.target)
        elif isinstance(s, ast.Return):
            self.report(
                "E0416", s.span, "`return` cannot leave a loop whose iterations run in parallel"
            )
            if s.value is not None:
                self.expr(s.value)
        elif isinstance(s, ast.Break):
            if depth == 0:
                self.report(
                    "E0416", s.span, "`break` cannot stop a loop whose iterations run in parallel"
                )
        elif isinstance(s, ast.If):
            self.expr(s.cond)
            self.block(s.body, depth)
            self.block(s.orelse, depth)
        elif isinstance(s, ast.While):
            self.expr(s.cond)
            self.block(s.body, depth + 1)
        elif isinstance(s, ast.For):
            self.expr(s.iterable)
            if not (s.parallel and self.par):
                self.block(s.body, depth + 1)
        elif isinstance(s, ast.Match):
            self.expr(s.subject)
            for case in s.cases:
                self.block(case.body, depth)
        elif isinstance(s, ast.Comptime):
            self.block(s.body, depth)

    def assign_target(self, target: ast.Expr) -> None:
        if isinstance(target, ast.Name):
            if self.par and target.id == self.loop_var:
                self.report(
                    "E0415", target.span, "the loop variable cannot be assigned in a `par for`"
                )
            elif self.par and target.id in self.seeds:
                self.report(
                    "E0415", target.span, f"`{target.id}` is declared outside the `par for`"
                )
            return
        if isinstance(target, ast.Index):
            self.receiver(target.obj)
            self.expr(target.index)
            if self.is_slot(target):
                return  # out[i]: each iteration writes its own item
        elif isinstance(target, ast.Attribute):
            self.receiver(target.obj)
        root = target
        while isinstance(root, ast.Index | ast.Attribute):
            root = root.obj
        self.write(root, target.span, "this changes data that other iterations can reach")

    def receiver(self, e: ast.Expr) -> None:
        """The object that is written through: a plain name is judged by the write itself."""
        if not isinstance(e, ast.Name):
            self.expr(e)

    def expr(self, e: ast.Expr) -> None:
        if isinstance(e, ast.Name):
            if e.id in self.slots:
                self.report(
                    "E0415",
                    e.span,
                    f"other iterations write `{e.id}`: only its item at the loop "
                    "variable may be read",
                )
        elif self.is_slot(e):
            pass
        elif isinstance(e, ast.Call):
            self.call(e)
            if isinstance(e.func, ast.Attribute):
                self.receiver(e.func.obj)
            elif isinstance(e.func, ast.Name) and e.func.id == "len" and len(e.args) == 1:
                self.receiver(e.args[0].value)  # the length does not change
                return
            for a in e.args:
                self.expr(a.value)
        elif isinstance(e, ast.ListLit):
            for i in e.items:
                self.expr(i)
        elif isinstance(e, ast.Unary):
            self.expr(e.operand)
        elif isinstance(e, ast.Binary):
            self.expr(e.left)
            self.expr(e.right)
        elif isinstance(e, ast.Ternary):
            self.expr(e.then)
            self.expr(e.cond)
            self.expr(e.otherwise)
        elif isinstance(e, ast.Index):
            self.expr(e.obj)
            self.expr(e.index)
        elif isinstance(e, ast.Attribute):
            self.expr(e.obj)

    def call(self, e: ast.Call) -> None:
        func = e.func
        if isinstance(func, ast.Name):
            name = func.id
            if name in self.c.funcs:
                self.user_call(e, name, [], self.c.funcs[name])
            elif name == "print" or name in IO_INTRINSICS:
                self.input_output(e.span)
        elif isinstance(func, ast.Attribute):
            ot = func.obj.ty
            if isinstance(ot, StructT):
                key = f"{ot.sname}.{func.name}"
                if key in self.c.funcs:
                    self.user_call(e, key, [func.obj], self.c.funcs[key])
            elif (isinstance(ot, ListT) and func.name in LIST_WRITES) or (
                isinstance(ot, DictT | SetT) and func.name in MAP_WRITES
            ):
                self.write(func.obj, e.span, "this changes data that other iterations can reach")

    def user_call(self, e: ast.Call, key: str, receiver: list[ast.Expr], f: Func) -> None:
        s = self.c.summaries[key]
        if s.io:
            self.input_output(e.span)
            return
        args: list[ast.Expr | None] = [*receiver, *([None] * (len(f.params) - len(receiver)))]
        k = len(receiver)
        for a in e.args:
            index = f.params.index(a.name) if a.name in f.params else k
            if a.name is None:
                k += 1
            if index < len(args):
                args[index] = a.value
        for i in sorted(s.muts):
            arg = args[i] if i < len(args) else None
            if arg is not None and (self.is_const(arg) or self.mentions(arg)):
                self.write(arg, e.span, f"`{key}` changes data that other iterations can reach")
                return


class RaceChecker:
    def __init__(self, funcs: dict[str, Func], consts: set[str]) -> None:
        self.funcs = funcs
        self.consts = consts
        self.summaries = {k: Summary() for k in funcs}

    def summarize(self) -> None:
        changed = True
        while changed:
            changed = False
            for key, f in self.funcs.items():
                new = Summary()
                for i, p in enumerate(f.params or [""]):
                    a = Analysis(self, {p} if p else set(), None)
                    a.taint(f.body)
                    a.block(f.body, 0)
                    new.io |= a.io
                    if a.shared and p:
                        new.muts.add(i)
                old = self.summaries[key]
                if new.io != old.io or new.muts != old.muts:
                    self.summaries[key] = new
                    changed = True

    def check_loop(self, loop: ParLoop) -> list[Diagnostic]:
        a = Analysis(self, loop.outer, loop.stmt.var)
        if not is_range(loop.stmt.iterable) and a.mentions(loop.stmt.iterable):
            a.tainted.add(loop.stmt.var)
        a.taint(loop.stmt.body)
        a.find_slots(loop.stmt.body)
        a.block(loop.stmt.body, 0)
        return a.errors


def check_races(funcs: dict[str, Func], consts: set[str], loops: list[ParLoop]) -> list[Diagnostic]:
    if not loops:
        return []
    rc = RaceChecker(funcs, consts)
    rc.summarize()
    errors: list[Diagnostic] = []
    for loop in loops:
        errors.extend(rc.check_loop(loop))
    return errors
