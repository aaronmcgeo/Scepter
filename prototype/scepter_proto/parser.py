"""Parser: tokens to AST (milestone M2).

A hand-written recursive-descent parser. There is one method per rule of the grammar in
docs/syntax-spec-v0.md, and each rule calls the rules of the next higher precedence. The same idea
as your Phase 0 calculator, with more rules.

Precedence is the order of the expression methods, loosest first:

    expr -> pipe -> ternary -> or -> and -> not -> comparison -> bit_or -> bit_xor -> bit_and
         -> shift -> sum -> term -> unary -> power -> postfix -> atom

Error recovery: when a statement or a top-level item is malformed, the error is recorded and the
parser skips to the next line (`synchronize`) so it can report several errors in one run. At the
end, if anything was recorded, `parse` raises CompileError with all of them.
"""

from __future__ import annotations

import sys
from collections.abc import Callable

from . import ast
from .diagnostics import CompileError, Diagnostic
from .source import Source, Span
from .tokens import Token, TokenKind

K = TokenKind

# Expressions and blocks may nest at most this deep (E0210). The parser is recursive; the limit
# keeps a hostile file from overflowing the stack. The Rust compiler uses the same number.
MAX_DEPTH = 100

# The parser needs about 25 Python frames per nesting level.
sys.setrecursionlimit(max(sys.getrecursionlimit(), 10_000))

# The most errors one file reports. After this many the parser stops (so does the Rust compiler).
MAX_ERRORS = 20

COMPARISONS = frozenset({K.EQEQ, K.NOTEQ, K.LT, K.LE, K.GT, K.GE})
AUG_OPS = {
    K.PLUSEQ: "+",
    K.MINUSEQ: "-",
    K.STAREQ: "*",
    K.SLASHEQ: "/",
    K.SLASHSLASHEQ: "//",
    K.PERCENTEQ: "%",
    K.STARSTAREQ: "**",
}
# What to call a token in "found ..." messages, when its text alone would be confusing.
TOKEN_NAMES = {
    K.NEWLINE: "end of line",
    K.INDENT: "an indented block",
    K.DEDENT: "the end of a block",
    K.EOF: "end of file",
}


def join(a: Span, b: Span) -> Span:
    """The span from the start of `a` to the end of `b`."""
    return Span(a.line, a.col, a.start, b.end)


class _Fail(Exception):
    """Internal: a syntax error. Caught where recovery happens and turned into a diagnostic."""

    def __init__(self, diagnostic: Diagnostic) -> None:
        super().__init__(diagnostic.title)
        self.diagnostic = diagnostic


def parse(tokens: list[Token], source: Source) -> ast.Module:
    """Build the AST for a whole file. Raises CompileError with every syntax error found."""
    return _Parser(tokens, source).parse_module()


class _Parser:
    def __init__(self, tokens: list[Token], source: Source) -> None:
        self.tokens = tokens
        self.source = source
        self.pos = 0
        self.depth = 0  # how deeply expressions and blocks are nested right now
        self.errors: list[Diagnostic] = []

    # ---- token helpers ----

    def peek(self, offset: int = 0) -> Token:
        """The token `offset` places ahead. The list ends with EOF; never look past it."""
        return self.tokens[min(self.pos + offset, len(self.tokens) - 1)]

    def at(self, *kinds: TokenKind) -> bool:
        return self.peek().kind in kinds

    def advance(self) -> Token:
        token = self.tokens[self.pos]
        if token.kind != K.EOF:
            self.pos += 1
        return token

    def previous(self) -> Token:
        return self.tokens[self.pos - 1]

    def accept(self, kind: TokenKind) -> Token | None:
        return self.advance() if self.at(kind) else None

    def describe(self, token: Token) -> str:
        return TOKEN_NAMES.get(token.kind) or f"`{token.text}`"

    def fail(self, code: str, title: str, span: Span, label: str = "", help: str = "") -> _Fail:
        """Build (not raise) an error: callers write `raise self.fail(...)`."""
        return _Fail(Diagnostic(code, title, span, label, help))

    def expected(self, what: str, help: str = "") -> _Fail:
        token = self.peek()
        return self.fail(
            "E0201", f"expected {what}", token.span, f"found {self.describe(token)}", help
        )

    def expect(self, kind: TokenKind, what: str) -> Token:
        if not self.at(kind):
            raise self.expected(what)
        return self.advance()

    def expect_newline(self) -> None:
        if not self.at(K.NEWLINE):
            raise self.expected("the end of the line")
        self.advance()

    def enter(self) -> None:
        """Count one more level of nesting, or fail when there are too many (E0210)."""
        self.depth += 1
        if self.depth > MAX_DEPTH:
            self.depth -= 1
            raise self.fail(
                "E0210",
                "nested too deeply",
                self.peek().span,
                f"more than {MAX_DEPTH} levels of nesting",
                "split this into several statements",
            )

    # ---- error recovery ----

    def synchronize(self) -> None:
        """Skip the broken statement: everything up to the end of its line, and the indented
        block under it, if it has one. Stops before a DEDENT that closes the enclosing block."""
        depth = 0
        while not self.at(K.EOF):
            token = self.advance()
            if token.kind == K.INDENT:
                depth += 1
            elif token.kind == K.DEDENT:
                if depth == 0:
                    self.pos -= 1  # not ours: it closes the block we are inside
                    return
                depth -= 1
                if depth == 0:
                    return
            elif token.kind == K.NEWLINE and depth == 0:
                if self.at(K.INDENT):
                    continue  # the broken line opened a block: skip it as well
                return

    def recover(self, error: _Fail, before: int) -> None:
        if len(self.errors) < MAX_ERRORS:
            self.errors.append(error.diagnostic)
        if len(self.errors) >= MAX_ERRORS:
            self.pos = len(self.tokens) - 1  # enough: jump to EOF, every loop ends there
            return
        self.synchronize()
        if self.pos == before and not self.at(K.EOF, K.DEDENT):
            self.advance()  # always make progress, or a stray token would loop forever

    # ---- the module and its items ----

    def parse_module(self) -> ast.Module:
        first = self.peek().span
        items: list[ast.Node] = []
        while not self.at(K.EOF):
            before = self.pos
            try:
                items.append(self.item())
            except _Fail as error:
                self.recover(error, before)
        if self.errors:
            raise CompileError(self.errors)
        span = join(first, self.peek().span) if items else first
        return ast.Module(span, items)

    def item(self) -> ast.Node:
        token = self.peek()
        if token.kind in (K.IMPORT, K.FROM):
            return self.import_item()
        if token.kind == K.DEF:
            return self.function()
        if token.kind in (K.STRUCT, K.MODEL):
            return self.struct_def()
        if token.kind == K.ENUM:
            return self.enum_def()
        if token.kind == K.NAME and self.peek(1).kind == K.COLON:
            return self.constant()
        if token.kind == K.INDENT:
            raise self.fail(
                "E0203", "unexpected indent", token.span, "this line is indented for no reason"
            )
        raise self.fail(
            "E0208",
            "statement not allowed at the top level",
            token.span,
            "only imports, `def`, `struct`, `enum`, `model` and constants may appear here",
            "put the code inside `def main():`",
        )

    def dotted_name(self, what: str) -> tuple[list[str], Span]:
        """`a.b.c`: the parts and the span of the last one."""
        first = self.expect(K.NAME, what)
        parts, end = [first.text], first.span
        while self.accept(K.DOT):
            part = self.expect(K.NAME, "a name after `.`")
            parts.append(part.text)
            end = part.span
        return parts, end

    def import_item(self) -> ast.Import:
        start = self.advance()  # `import` or `from`
        path, end = self.dotted_name("a module name")
        names: list[str] | None = None
        if start.kind == K.FROM:
            self.expect(K.IMPORT, "`import`")
            first = self.expect(K.NAME, "a name to import")
            names, end = [first.text], first.span
            while self.accept(K.COMMA):
                name = self.expect(K.NAME, "a name to import")
                names.append(name.text)
                end = name.span
        self.expect_newline()
        return ast.Import(join(start.span, end), path, names)

    def constant(self) -> ast.ConstDef:
        name = self.expect(K.NAME, "a constant name")
        self.expect(K.COLON, "`:`")
        type_ = self.type()
        self.expect(K.ASSIGN, "`=`")
        value = self.expr()
        self.expect_newline()
        return ast.ConstDef(join(name.span, value.span), name.text, name.span, type_, value)

    def function(self) -> ast.FuncDef:
        start = self.expect(K.DEF, "`def`")
        name = self.expect(K.NAME, "a function name")
        if self.at(K.LBRACKET):
            raise self.fail(
                "E0209",
                "generic functions are not supported yet",
                self.peek().span,
                "user-defined generics are deferred to Phase 2",
                "write one function per type for now",
            )
        self.expect(K.LPAREN, "`(`")
        params = self.params()
        self.expect(K.RPAREN, "`)`")
        ret = self.type() if self.accept(K.ARROW) else None
        self.expect(K.COLON, "`:`")
        body = self.block()
        return ast.FuncDef(join(start.span, name.span), name.text, name.span, params, ret, body)

    def params(self) -> list[ast.Param]:
        params: list[ast.Param] = []
        while not self.at(K.RPAREN):
            name = self.expect(K.NAME, "a parameter name")
            if name.text == "self" and not self.at(K.COLON):
                params.append(ast.Param(name.span, "self", None))
            else:
                self.expect(K.COLON, "`:` and a type (every parameter needs a type)")
                type_ = self.type()
                params.append(ast.Param(join(name.span, type_.span), name.text, type_))
            if not self.accept(K.COMMA):
                break
        return params

    def struct_def(self) -> ast.StructDef:
        keyword = self.advance()  # `struct` or `model`
        name = self.expect(K.NAME, "a name")
        self.expect(K.COLON, "`:`")
        self.expect_block_start()
        fields: list[ast.Field] = []
        methods: list[ast.FuncDef] = []
        while not self.at(K.DEDENT, K.EOF):
            before = self.pos
            try:
                if self.at(K.DEF):
                    methods.append(self.function())
                elif self.at(K.PASS):
                    self.advance()
                    self.expect_newline()
                elif self.at(K.NAME):
                    fields.append(self.field())
                else:
                    raise self.expected("a field, a method or `pass`")
            except _Fail as error:
                self.recover(error, before)
        self.expect(K.DEDENT, "the end of the block")
        return ast.StructDef(
            join(keyword.span, name.span),
            name.text,
            name.span,
            fields,
            methods,
            is_model=keyword.kind == K.MODEL,
        )

    def field(self) -> ast.Field:
        name = self.expect(K.NAME, "a field name")
        self.expect(K.COLON, "`:` and a type")
        type_ = self.type()
        default = self.expr() if self.accept(K.ASSIGN) else None
        self.expect_newline()
        return ast.Field(join(name.span, type_.span), name.text, type_, default)

    def enum_def(self) -> ast.EnumDef:
        keyword = self.advance()
        name = self.expect(K.NAME, "an enum name")
        self.expect(K.COLON, "`:`")
        self.expect_block_start()
        variants: list[ast.Variant] = []
        while not self.at(K.DEDENT, K.EOF):
            before = self.pos
            try:
                variant = self.expect(K.NAME, "a variant name")
                payload: list[ast.TypeRef] = []
                if self.accept(K.LPAREN):
                    payload.append(self.type())
                    while self.accept(K.COMMA):
                        payload.append(self.type())
                    self.expect(K.RPAREN, "`)`")
                self.expect_newline()
                variants.append(ast.Variant(variant.span, variant.text, payload))
            except _Fail as error:
                self.recover(error, before)
        self.expect(K.DEDENT, "the end of the block")
        return ast.EnumDef(join(keyword.span, name.span), name.text, name.span, variants)

    # ---- types ----

    def type(self) -> ast.TypeRef:
        if self.at(K.NONE):
            token = self.advance()
            return ast.TypeRef(token.span, "None")
        if not self.at(K.NAME):
            token = self.peek()
            raise self.fail("E0206", "expected a type", token.span, f"found {self.describe(token)}")
        name = self.advance()
        text, end = name.text, name.span
        while self.at(K.DOT) and self.peek(1).kind == K.NAME:  # a type from a module: geo.Point
            self.advance()
            part = self.advance()
            text, end = f"{text}.{part.text}", part.span
        args: list[ast.TypeRef | ast.IntDim] = []
        if self.accept(K.LBRACKET):
            args.append(self.type_arg())
            while self.accept(K.COMMA):
                args.append(self.type_arg())
            end = self.expect(K.RBRACKET, "`]`").span
        return ast.TypeRef(join(name.span, end), text, args)

    def type_arg(self) -> ast.TypeRef | ast.IntDim:
        if self.at(K.INT):
            token = self.advance()
            return ast.IntDim(token.span, int(token.value or 0))
        return self.type()

    # ---- blocks and statements ----

    def expect_block_start(self) -> None:
        """After a `:` that opens a block: NEWLINE then INDENT."""
        if not self.at(K.NEWLINE):
            token = self.peek()
            raise self.fail(
                "E0202",
                "expected an indented block",
                token.span,
                f"found {self.describe(token)} on the same line",
                "put the body on the next line, indented",
            )
        newline = self.advance()
        if not self.at(K.INDENT):
            raise self.fail(
                "E0202",
                "expected an indented block",
                newline.span,
                "the block after this `:` is empty or not indented",
                "indent the body, or write `pass`",
            )
        self.advance()

    def block(self) -> list[ast.Stmt]:
        self.expect_block_start()
        self.enter()
        try:
            stmts: list[ast.Stmt] = []
            while not self.at(K.DEDENT, K.EOF):
                before = self.pos
                try:
                    stmts.append(self.statement())
                except _Fail as error:
                    self.recover(error, before)
            self.expect(K.DEDENT, "the end of the block")
            return stmts
        finally:
            self.depth -= 1

    def statement(self) -> ast.Stmt:
        kind = self.peek().kind
        if kind == K.IF:
            return self.if_stmt()
        if kind == K.WHILE:
            return self.while_stmt()
        if kind in (K.FOR, K.PAR):
            return self.for_stmt()
        if kind == K.MATCH:
            return self.match_stmt()
        if kind == K.COMPTIME:
            start = self.advance()
            self.expect(K.COLON, "`:`")
            return ast.Comptime(start.span, self.block())
        if kind == K.INDENT:
            token = self.peek()
            raise self.fail(
                "E0203", "unexpected indent", token.span, "this line is indented for no reason"
            )
        if kind in (K.IMPORT, K.FROM):
            token = self.peek()
            raise self.fail(
                "E0209",
                "imports are only allowed at the top level",
                token.span,
                "move it to the top of the file",
            )
        if kind in (K.DEF, K.STRUCT, K.ENUM, K.MODEL):
            token = self.peek()
            raise self.fail(
                "E0209",
                "nested definitions are not supported yet",
                token.span,
                "define it at the top level of the file",
            )
        stmt = self.simple_statement()
        self.expect_newline()
        return stmt

    def simple_statement(self) -> ast.Stmt:
        token = self.peek()
        if token.kind == K.PASS:
            return ast.Pass(self.advance().span)
        if token.kind == K.BREAK:
            return ast.Break(self.advance().span)
        if token.kind == K.CONTINUE:
            return ast.Continue(self.advance().span)
        if token.kind == K.RETURN:
            self.advance()
            if self.at(K.NEWLINE):
                return ast.Return(token.span, None)
            value = self.expr()
            return ast.Return(join(token.span, value.span), value)

        expr = self.expr()
        if self.at(K.ASSIGN):
            self.check_target(expr)
            self.advance()
            value = self.expr()
            return ast.Assign(join(expr.span, value.span), expr, None, value)
        if self.at(K.COLON):  # `x: T = value`, a declaration with a type
            if not isinstance(expr, ast.Name):
                raise self.fail(
                    "E0204", "invalid assignment target", expr.span, "only a name can have a type"
                )
            self.advance()
            annotation = self.type()
            self.expect(K.ASSIGN, "`=` and a value")
            value = self.expr()
            return ast.Assign(join(expr.span, value.span), expr, annotation, value)
        if self.peek().kind in AUG_OPS:
            self.check_target(expr)
            op = AUG_OPS[self.advance().kind]
            value = self.expr()
            return ast.AugAssign(join(expr.span, value.span), op, expr, value)
        return ast.ExprStmt(expr.span, expr)

    def check_target(self, expr: ast.Expr) -> None:
        if not isinstance(expr, ast.Name | ast.Index | ast.Attribute):
            raise self.fail(
                "E0204",
                "invalid assignment target",
                expr.span,
                "you can only assign to a name, an item `xs[i]` or a field `p.x`",
            )

    def if_stmt(self) -> ast.If:
        start = self.advance()  # `if` or `elif`
        cond = self.expr()
        self.expect(K.COLON, "`:`")
        body = self.block()
        orelse: list[ast.Stmt] = []
        if self.at(K.ELIF):
            orelse = [self.if_stmt()]  # an elif is an If nested in the else part
        elif self.accept(K.ELSE):
            self.expect(K.COLON, "`:`")
            orelse = self.block()
        return ast.If(start.span, cond, body, orelse)

    def while_stmt(self) -> ast.While:
        start = self.advance()
        cond = self.expr()
        self.expect(K.COLON, "`:`")
        return ast.While(start.span, cond, self.block())

    def for_stmt(self) -> ast.For:
        start = self.peek()
        parallel = self.accept(K.PAR) is not None
        self.expect(K.FOR, "`for`")
        var = self.expect(K.NAME, "a loop variable name")
        self.expect(K.IN, "`in`")
        iterable = self.expr()
        self.expect(K.COLON, "`:`")
        return ast.For(start.span, var.text, var.span, iterable, self.block(), parallel)

    def match_stmt(self) -> ast.Match:
        start = self.advance()
        subject = self.expr()
        self.expect(K.COLON, "`:`")
        self.expect_block_start()
        cases: list[ast.Case] = []
        while not self.at(K.DEDENT, K.EOF):
            before = self.pos
            try:
                case = self.expect(K.CASE, "`case`")
                pattern = self.pattern()
                self.expect(K.COLON, "`:`")
                cases.append(ast.Case(case.span, pattern, self.block()))
            except _Fail as error:
                self.recover(error, before)
        self.expect(K.DEDENT, "the end of the block")
        if not cases and not self.errors:
            raise self.fail(
                "E0201", "expected `case`", start.span, "a `match` needs at least one `case`"
            )
        return ast.Match(start.span, subject, cases)

    # ---- patterns ----

    def pattern(self) -> ast.Pattern:
        token = self.peek()
        if token.kind in (K.INT, K.STRING, K.TRUE, K.FALSE, K.MINUS):
            return ast.LiteralPat(token.span, self.literal_pattern_value())
        if token.kind != K.NAME:
            raise self.fail(
                "E0207",
                "invalid pattern",
                token.span,
                f"found {self.describe(token)}",
                "use `_`, a literal, a name, or a variant like `Circle(r)`",
            )
        first = self.advance()
        if not self.at(K.DOT, K.LPAREN):
            if first.text == "_":
                return ast.WildcardPat(first.span)
            return ast.NamePat(first.span, first.text)
        enum_name: str | None = None
        variant = first
        if self.accept(K.DOT):
            enum_name = first.text
            variant = self.expect(K.NAME, "a variant name")
        bindings: list[str | None] = []
        end = variant.span
        if self.accept(K.LPAREN):
            while not self.at(K.RPAREN):
                bind = self.expect(K.NAME, "a name or `_`")
                bindings.append(None if bind.text == "_" else bind.text)
                if not self.accept(K.COMMA):
                    break
            end = self.expect(K.RPAREN, "`)`").span
        return ast.VariantPat(join(first.span, end), enum_name, variant.text, bindings)

    def literal_pattern_value(self) -> ast.Expr:
        token = self.advance()
        if token.kind == K.MINUS:
            number = self.expect(K.INT, "a number after `-`")
            lit = ast.IntLit(number.span, int(number.value or 0), number.suffix)
            return ast.Unary(join(token.span, number.span), "-", lit)
        if token.kind == K.INT:
            return ast.IntLit(token.span, int(token.value or 0), token.suffix)
        if token.kind == K.STRING:
            return ast.StrLit(token.span, str(token.value))
        return ast.BoolLit(token.span, token.kind == K.TRUE)

    # ---- expressions, loosest binding first ----

    def expr(self) -> ast.Expr:
        self.enter()
        try:
            return self.pipe()
        finally:
            self.depth -= 1

    def pipe(self) -> ast.Expr:
        left = self.ternary()
        while self.at(K.PIPEGT):
            self.advance()
            right = self.ternary()
            span = join(left.span, right.span)
            # `x |> f` is `f(x)`; `x |> f(y)` is `f(x, y)`: the left value becomes argument one.
            first = ast.Arg(left.span, None, left)
            if isinstance(right, ast.Call):
                left = ast.Call(span, right.func, [first, *right.args])
            else:
                left = ast.Call(span, right, [first])
        return left

    def ternary(self) -> ast.Expr:
        then = self.or_expr()
        if self.accept(K.IF):
            cond = self.or_expr()
            self.expect(K.ELSE, "`else` (a conditional expression needs both branches)")
            self.enter()
            try:
                otherwise = self.ternary()
            finally:
                self.depth -= 1
            return ast.Ternary(join(then.span, otherwise.span), cond, then, otherwise)
        return then

    def binary_level(self, operand: Callable[[], ast.Expr], kinds: set[TokenKind]) -> ast.Expr:
        """One left-associative level: `operand { op operand }`."""
        left = operand()
        while self.peek().kind in kinds:
            op = self.advance()
            right = operand()
            left = ast.Binary(join(left.span, right.span), op.text, left, right)
        return left

    def or_expr(self) -> ast.Expr:
        return self.binary_level(self.and_expr, {K.OR})

    def and_expr(self) -> ast.Expr:
        return self.binary_level(self.not_expr, {K.AND})

    def not_expr(self) -> ast.Expr:
        if self.at(K.NOT):
            op = self.advance()
            self.enter()
            try:
                operand = self.not_expr()
            finally:
                self.depth -= 1
            return ast.Unary(join(op.span, operand.span), "not", operand)
        return self.comparison()

    def comparison(self) -> ast.Expr:
        left = self.bit_or()
        if self.peek().kind not in COMPARISONS:
            return left
        op = self.advance()
        right = self.bit_or()
        node = ast.Binary(join(left.span, right.span), op.text, left, right)
        if self.peek().kind in COMPARISONS:  # a < b < c
            second = self.peek()
            raise self.fail(
                "E0205",
                "comparison operators cannot be chained",
                second.span,
                "compare two values at a time",
                "use `and`, for example `a < b and b < c`",
            )
        return node

    def bit_or(self) -> ast.Expr:
        return self.binary_level(self.bit_xor, {K.PIPE})

    def bit_xor(self) -> ast.Expr:
        return self.binary_level(self.bit_and, {K.CARET})

    def bit_and(self) -> ast.Expr:
        return self.binary_level(self.shift, {K.AMP})

    def shift(self) -> ast.Expr:
        return self.binary_level(self.sum, {K.LSHIFT, K.RSHIFT})

    def sum(self) -> ast.Expr:
        return self.binary_level(self.term, {K.PLUS, K.MINUS})

    def term(self) -> ast.Expr:
        return self.binary_level(self.unary, {K.STAR, K.SLASH, K.SLASHSLASH, K.PERCENT, K.AT})

    def unary(self) -> ast.Expr:
        if self.at(K.MINUS, K.TILDE):
            op = self.advance()
            self.enter()
            try:
                operand = self.unary()  # recursion allows `--x`
            finally:
                self.depth -= 1
            return ast.Unary(join(op.span, operand.span), op.text, operand)
        return self.power()

    def power(self) -> ast.Expr:
        base = self.postfix()
        if self.at(K.STARSTAR):
            self.advance()
            # The right side is a whole `unary`: that makes ** right-associative
            # (2 ** 3 ** 2 is 2 ** (3 ** 2)) and lets the exponent start with a minus sign.
            self.enter()
            try:
                exponent = self.unary()
            finally:
                self.depth -= 1
            return ast.Binary(join(base.span, exponent.span), "**", base, exponent)
        return base

    def postfix(self) -> ast.Expr:
        node = self.atom()
        while True:
            if self.at(K.LPAREN):
                node = self.call(node)
            elif self.at(K.LBRACKET):
                self.advance()
                index = self.expr()
                end = self.expect(K.RBRACKET, "`]`")
                node = ast.Index(join(node.span, end.span), node, index)
            elif self.at(K.DOT):
                self.advance()
                name = self.expect(K.NAME, "a field or method name after `.`")
                node = ast.Attribute(join(node.span, name.span), node, name.text, name.span)
            else:
                return node

    def call(self, func: ast.Expr) -> ast.Call:
        self.expect(K.LPAREN, "`(`")
        args: list[ast.Arg] = []
        while not self.at(K.RPAREN):
            if self.at(K.NAME) and self.peek(1).kind == K.ASSIGN:  # a keyword argument
                name = self.advance()
                self.advance()
                value = self.expr()
                args.append(ast.Arg(join(name.span, value.span), name.text, value))
            else:
                value = self.expr()
                args.append(ast.Arg(value.span, None, value))
            if not self.accept(K.COMMA):
                break
        end = self.expect(K.RPAREN, "`)` to close the call")
        return ast.Call(join(func.span, end.span), func, args)

    def atom(self) -> ast.Expr:
        token = self.peek()
        kind = token.kind
        if kind == K.INT:
            self.advance()
            return ast.IntLit(token.span, int(token.value or 0), token.suffix)
        if kind == K.FLOAT:
            self.advance()
            return ast.FloatLit(token.span, float(token.value or 0.0), token.suffix)
        if kind == K.STRING:
            self.advance()
            return ast.StrLit(token.span, str(token.value))
        if kind in (K.TRUE, K.FALSE):
            self.advance()
            return ast.BoolLit(token.span, kind == K.TRUE)
        if kind == K.NONE:
            self.advance()
            return ast.NoneLit(token.span)
        if kind == K.NAME:
            self.advance()
            return ast.Name(token.span, token.text)
        if kind == K.LPAREN:
            self.advance()
            inner = self.expr()
            self.expect(K.RPAREN, "`)`")
            return inner
        if kind == K.LBRACKET:
            self.advance()
            items: list[ast.Expr] = []
            while not self.at(K.RBRACKET):
                items.append(self.expr())
                if not self.accept(K.COMMA):
                    break
            end = self.expect(K.RBRACKET, "`]`")
            return ast.ListLit(join(token.span, end.span), items)
        if kind == K.LBRACE:
            raise self.fail(
                "E0209",
                "dictionary and set literals are not supported yet",
                token.span,
                "there is no `{ }` syntax in v0",
            )
        raise self.fail(
            "E0201", "expected an expression", token.span, f"found {self.describe(token)}"
        )
