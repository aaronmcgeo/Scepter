//! Parser: tokens to AST. A port of `prototype/scepter_proto/parser.py`.
//!
//! Statements and definitions are parsed by recursive descent, one method per rule of the grammar
//! in docs/syntax-spec-v0.md. Binary operators use **Pratt parsing**: every operator has a binding
//! power, and `binary(min_bp)` keeps consuming operators that bind at least that tightly. The
//! binding powers reproduce the spec's precedence table (loosest first):
//!
//! ```text
//! |>  <  ternary  <  or  <  and  <  not  <  comparison  <  |  <  ^  <  &  <  <<  >>  <  + -
//!     <  * / // % @  <  unary - ~  <  **  <  postfix (call, index, attribute)  <  atom
//! ```
//!
//! `|>` and the ternary are not binary operators in the Pratt sense (the ternary has three
//! operands), so they have their own small methods. `x |> f(y)` is rewritten to `f(x, y)` here.
//!
//! Error recovery: when a statement or a top-level item is malformed, the error is recorded and the
//! parser skips to the next line (`synchronize`) so one run reports several errors. At most
//! `MAX_ERRORS` are kept; after that the parser stops.

use std::collections::HashSet;

use crate::ast::{
    Arg, BinOp, Case, ConstDef, Decorator, EnumDef, Expr, ExprId, ExprKind, Field, FuncDef, Item,
    Module, Param, Pattern, PatternKind, Stmt, StmtKind, StructDef, TypeArg, TypeRef, UnOp,
    Variant,
};
use crate::diagnostics::{CompileError, Diagnostic};
use crate::source::Span;
use crate::tokens::{Token, TokenKind, TokenKind as K, TokenValue, keyword};

/// The most errors one file reports (the parser stops after this many).
pub const MAX_ERRORS: usize = 20;

/// Expressions and blocks may nest at most this deep (E0210). The parser is recursive; the limit
/// keeps a hostile file from overflowing the stack.
pub const MAX_DEPTH: usize = 100;

type PResult<T> = Result<T, Diagnostic>;

// Binding powers, loosest first. `not` is a prefix operator sitting between `and` and comparison.
const BP_OR: u8 = 1;
const BP_AND: u8 = 2;
const BP_NOT: u8 = 3;
const BP_CMP: u8 = 4;
const BP_BIT_OR: u8 = 5;
const BP_BIT_XOR: u8 = 6;
const BP_BIT_AND: u8 = 7;
const BP_SHIFT: u8 = 8;
const BP_SUM: u8 = 9;
const BP_TERM: u8 = 10;

/// The binding power and operator of a binary operator token (all left-associative).
fn infix(kind: TokenKind) -> Option<(u8, BinOp)> {
    Some(match kind {
        K::OR => (BP_OR, BinOp::Or),
        K::AND => (BP_AND, BinOp::And),
        K::EQEQ => (BP_CMP, BinOp::Eq),
        K::NOTEQ => (BP_CMP, BinOp::Ne),
        K::LT => (BP_CMP, BinOp::Lt),
        K::LE => (BP_CMP, BinOp::Le),
        K::GT => (BP_CMP, BinOp::Gt),
        K::GE => (BP_CMP, BinOp::Ge),
        K::PIPE => (BP_BIT_OR, BinOp::BitOr),
        K::CARET => (BP_BIT_XOR, BinOp::BitXor),
        K::AMP => (BP_BIT_AND, BinOp::BitAnd),
        K::LSHIFT => (BP_SHIFT, BinOp::Shl),
        K::RSHIFT => (BP_SHIFT, BinOp::Shr),
        K::PLUS => (BP_SUM, BinOp::Add),
        K::MINUS => (BP_SUM, BinOp::Sub),
        K::STAR => (BP_TERM, BinOp::Mul),
        K::SLASH => (BP_TERM, BinOp::Div),
        K::SLASHSLASH => (BP_TERM, BinOp::FloorDiv),
        K::PERCENT => (BP_TERM, BinOp::Mod),
        K::AT => (BP_TERM, BinOp::MatMul),
        _ => return None,
    })
}

fn aug_op(kind: TokenKind) -> Option<BinOp> {
    Some(match kind {
        K::PLUSEQ => BinOp::Add,
        K::MINUSEQ => BinOp::Sub,
        K::STAREQ => BinOp::Mul,
        K::SLASHEQ => BinOp::Div,
        K::SLASHSLASHEQ => BinOp::FloorDiv,
        K::PERCENTEQ => BinOp::Mod,
        K::STARSTAREQ => BinOp::Pow,
        _ => return None,
    })
}

fn is_comparison(kind: TokenKind) -> bool {
    matches!(kind, K::EQEQ | K::NOTEQ | K::LT | K::LE | K::GT | K::GE)
}

/// Build the AST for a whole file. Returns every syntax error found (at most `MAX_ERRORS`).
pub fn parse(tokens: Vec<Token>) -> Result<Module, CompileError> {
    parse_from(tokens, 0)
}

/// Like `parse`, numbering expressions from `first_id` (the files of one program share one
/// numbering, so ids stay unique after the modules are merged).
pub fn parse_from(tokens: Vec<Token>, first_id: ExprId) -> Result<Module, CompileError> {
    let (module, diagnostics) = parse_tolerant(tokens, first_id);
    if diagnostics.is_empty() {
        Ok(module)
    } else {
        Err(CompileError { diagnostics })
    }
}

/// For editors: the errors, and a module of everything that could be understood. A statement or
/// definition with an error is left out; the ones around it are there.
pub fn parse_tolerant(tokens: Vec<Token>, first_id: ExprId) -> (Module, Vec<Diagnostic>) {
    let mut parser = Parser::new(tokens);
    parser.next_id = first_id;
    parser.parse_module()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<Diagnostic>,
    next_id: ExprId,
    /// How deeply expressions and blocks are nested right now.
    depth: usize,
    /// The first `try`: `PyError` comes from the library, which is imported for it.
    uses_try: Option<Span>,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Parser {
            tokens,
            pos: 0,
            errors: Vec::new(),
            next_id: 0,
            depth: 0,
            uses_try: None,
        }
    }

    /// Run `f` one nesting level deeper, or fail when there are too many levels (E0210).
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= MAX_DEPTH {
            return Err(Diagnostic::new(
                "E0210",
                "nested too deeply",
                self.peek().span,
                format!("more than {MAX_DEPTH} levels of nesting"),
                "split this into several statements",
            ));
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }

    // ---- token helpers ----

    /// The token `offset` places ahead. The list ends with EOF; never look past it.
    fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn peek(&self) -> &Token {
        self.peek_at(0)
    }

    fn kind(&self) -> TokenKind {
        self.peek().kind
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.kind() == kind
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.pos].clone();
        if token.kind != K::EOF {
            self.pos += 1;
        }
        token
    }

    fn accept(&mut self, kind: TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.advance())
        } else {
            None
        }
    }

    /// What to call a token in "found ..." messages.
    fn describe(token: &Token) -> String {
        match token.kind {
            K::NEWLINE => "end of line".to_string(),
            K::INDENT => "an indented block".to_string(),
            K::DEDENT => "the end of a block".to_string(),
            K::EOF => "end of file".to_string(),
            _ => format!("`{}`", token.text),
        }
    }

    fn expected(&self, what: &str, help: &str) -> Diagnostic {
        let token = self.peek();
        if token.kind == K::AS {
            return Diagnostic::new(
                "E0108",
                "`as` is a reserved word",
                token.span,
                "reserved for a future version of Scepter",
                "choose another name",
            );
        }
        Diagnostic::new(
            "E0201",
            format!("expected {what}"),
            token.span,
            format!("found {}", Self::describe(token)),
            help,
        )
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> PResult<Token> {
        if !self.at(kind) {
            return Err(self.expected(what, ""));
        }
        Ok(self.advance())
    }

    fn expect_newline(&mut self) -> PResult<()> {
        if !self.at(K::NEWLINE) {
            return Err(self.expected("the end of the line", ""));
        }
        self.advance();
        Ok(())
    }

    fn mk(&mut self, span: Span, kind: ExprKind) -> Expr {
        let id = self.next_id;
        self.next_id += 1;
        Expr { id, span, kind }
    }

    // ---- error recovery ----

    /// Skip the broken statement: everything up to the end of its line, and the indented block
    /// under it, if it has one. Stops before a DEDENT that closes the enclosing block.
    fn synchronize(&mut self) {
        let mut depth = 0;
        while !self.at(K::EOF) {
            let token = self.advance();
            match token.kind {
                K::INDENT => depth += 1,
                K::DEDENT => {
                    if depth == 0 {
                        self.pos -= 1; // not ours: it closes the block we are inside
                        return;
                    }
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                K::NEWLINE if depth == 0 => {
                    if self.at(K::INDENT) {
                        continue; // the broken line opened a block: skip it as well
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    fn recover(&mut self, error: Diagnostic, before: usize) {
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(error);
        }
        if self.errors.len() >= MAX_ERRORS {
            // Enough: stop parsing. Every loop ends at EOF.
            self.pos = self.tokens.len() - 1;
            return;
        }
        self.synchronize();
        if self.pos == before && !self.at(K::EOF) && !self.at(K::DEDENT) {
            self.advance(); // always make progress, or a stray token would loop forever
        }
    }

    // ---- the module and its items ----

    fn parse_module(mut self) -> (Module, Vec<Diagnostic>) {
        let first = self.peek().span;
        let mut parts: Vec<Part> = Vec::new();
        while !self.at(K::EOF) {
            let before = self.pos;
            let result = if self.at_python_import() {
                self.python_import()
                    .map(|all| parts.extend(all.into_iter().map(Part::Item)))
            } else if self.at_item() {
                self.item().map(|item| parts.push(Part::Item(item)))
            } else {
                self.top_statement().map(|s| parts.push(Part::Stmt(s)))
            };
            if let Err(error) = result {
                self.recover(error, before);
            }
        }
        let mut items = self.program(parts);
        if let Some(span) = self.uses_try {
            items.push(Item::Import {
                span,
                path: vec!["std".to_string(), "python".to_string()],
                names: None,
            });
        }
        let span = if items.is_empty() {
            first
        } else {
            first.join(self.peek().span)
        };
        let module = Module {
            span,
            items,
            expr_count: self.next_id,
        };
        (module, self.errors)
    }

    /// Does a definition start here, and not a statement?
    fn at_item(&self) -> bool {
        match self.kind() {
            K::IMPORT | K::FROM | K::AT | K::DEF | K::STRUCT | K::MODEL | K::ENUM => true,
            K::AS | K::INDENT => true, // the errors for these are the same as in v0
            K::NAME => self.peek_at(1).kind == K::COLON,
            _ => false,
        }
    }

    fn top_statement(&mut self) -> PResult<Stmt> {
        if self.at(K::RETURN) {
            return Err(Diagnostic::new(
                "E0208",
                "`return` outside of a function",
                self.peek().span,
                "there is nobody to return to",
                "`exit(0)` ends the program: `from std.env import exit`",
            ));
        }
        self.statement()
    }

    /// Statements at the top level are the body of `main`. In a file that has some, `NAME: type = value` is one too, unless it is plain
    /// and nothing changes it: then it stays a constant, which types and functions can use.
    fn program(&mut self, parts: Vec<Part>) -> Vec<Item> {
        let first = parts.iter().find_map(|p| match p {
            Part::Stmt(s) => Some(s.span),
            Part::Item(_) => None,
        });
        let Some(first) = first else {
            let item = |p| match p {
                Part::Item(i) => Some(i),
                Part::Stmt(_) => None,
            };
            return parts.into_iter().filter_map(item).collect();
        };
        let mut changed = HashSet::new();
        let mut constants: HashSet<String> = HashSet::new();
        let mut twice: HashSet<String> = HashSet::new();
        for p in &parts {
            match p {
                Part::Stmt(s) => assigned(std::slice::from_ref(s), &mut changed),
                Part::Item(Item::Const(c)) if !constants.insert(c.name.clone()) => {
                    twice.insert(c.name.clone());
                }
                Part::Item(_) => {}
            }
        }
        constants.retain(|c| !changed.contains(c) && !twice.contains(c));
        let (mut items, mut body) = (Vec::new(), Vec::new());
        for p in parts {
            match p {
                Part::Stmt(s) => body.push(s),
                Part::Item(Item::Const(c))
                    if !c.from_python
                        && !(constants.contains(&c.name) && is_plain(&c.value, &constants)) =>
                {
                    // Also for those that come later and use it.
                    constants.remove(&c.name);
                    let target = self.mk(c.name_span, ExprKind::Name(c.name));
                    body.push(Stmt {
                        span: c.span,
                        kind: StmtKind::Assign {
                            target,
                            annotation: Some(c.ty),
                            value: c.value,
                        },
                    });
                }
                Part::Item(i) => items.push(i),
            }
        }
        let written = items.iter().find_map(|i| match i {
            Item::Func(f) if f.name == "main" => Some(f.name_span.line),
            _ => None,
        });
        if let Some(line) = written {
            if self.errors.len() < MAX_ERRORS {
                self.errors.push(Diagnostic::new(
                    "E0304",
                    "a program with `main` and with statements beside it",
                    first,
                    format!("`main` is in line {line}"),
                    "put this into `main`, or take `def main():` away",
                ));
            }
            return items;
        }
        items.push(Item::Func(FuncDef {
            decorators: Vec::new(),
            span: first,
            name: "main".to_string(),
            name_span: first,
            params: Vec::new(),
            ret: None,
            body,
            top_level: true,
        }));
        items
    }

    fn item(&mut self) -> PResult<Item> {
        let token = self.peek().clone();
        match token.kind {
            K::IMPORT | K::FROM => self.import_item(),
            K::AT => self.decorated(),
            K::DEF => Ok(Item::Func(self.function()?)),
            K::STRUCT | K::MODEL => Ok(Item::Struct(self.struct_def()?)),
            K::ENUM => Ok(Item::Enum(self.enum_def()?)),
            K::NAME if self.peek_at(1).kind == K::COLON => Ok(Item::Const(self.constant()?)),
            K::AS => Err(self.expected("a definition", "")),
            K::INDENT => Err(Diagnostic::new(
                "E0203",
                "unexpected indent",
                token.span,
                "this line is indented for no reason",
                "",
            )),
            _ => Err(Diagnostic::new(
                "E0208",
                "statement not allowed at the top level",
                token.span,
                "only imports, `def`, `struct`, `enum`, `model` and constants may appear here",
                "put the code inside `def main():`",
            )),
        }
    }

    /// `@name` or `@name(...)`, each on a line of its own, and then the definition.
    fn decorated(&mut self) -> PResult<Item> {
        let mut decorators = Vec::new();
        while self.at(K::AT) {
            let at = self.advance();
            let name = self.expect(K::NAME, "a name after `@`")?;
            let (mut span, mut args) = (at.span.join(name.span), Vec::new());
            if self.at(K::LPAREN) {
                self.advance();
                args = self.args()?;
                span = span.join(self.expect(K::RPAREN, "`)`")?.span);
            }
            self.expect_newline()?;
            decorators.push(Decorator {
                span,
                name: name.text,
                args,
            });
        }
        match self.kind() {
            K::DEF => {
                let mut f = self.function()?;
                f.decorators = decorators;
                Ok(Item::Func(f))
            }
            K::STRUCT | K::MODEL => {
                let mut s = self.struct_def()?;
                s.decorators = decorators;
                Ok(Item::Struct(s))
            }
            _ => Err(self.expected("`def` or `struct` after a line with `@`", "")),
        }
    }

    fn constant(&mut self) -> PResult<ConstDef> {
        let name = self.expect(K::NAME, "a constant name")?;
        self.expect(K::COLON, "`:`")?;
        let ty = self.type_ref()?;
        self.expect(K::ASSIGN, "`=`")?;
        let value = self.expr()?;
        self.expect_newline()?;
        Ok(ConstDef {
            span: name.span.join(value.span),
            name: name.text,
            name_span: name.span,
            ty,
            value,
            from_python: false,
        })
    }

    fn function(&mut self) -> PResult<FuncDef> {
        let start = self.expect(K::DEF, "`def`")?;
        let name = self.expect(K::NAME, "a function name")?;
        if self.at(K::LBRACKET) {
            return Err(Diagnostic::new(
                "E0209",
                "generic functions are not supported yet",
                self.peek().span,
                "user-defined generics are deferred to Phase 2",
                "write one function per type for now",
            ));
        }
        self.expect(K::LPAREN, "`(`")?;
        let params = self.params()?;
        self.expect(K::RPAREN, "`)`")?;
        let ret = if self.accept(K::ARROW).is_some() {
            Some(self.type_ref()?)
        } else {
            None
        };
        self.expect(K::COLON, "`:`")?;
        let body = self.block()?;
        Ok(FuncDef {
            decorators: Vec::new(),
            span: start.span.join(name.span),
            name: name.text,
            name_span: name.span,
            params,
            ret,
            body,
            top_level: false,
        })
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        let mut params = Vec::new();
        while !self.at(K::RPAREN) {
            let name = self.expect(K::NAME, "a parameter name")?;
            if name.text == "self" && !self.at(K::COLON) {
                params.push(Param {
                    span: name.span,
                    name: "self".to_string(),
                    ty: None,
                });
            } else {
                self.expect(K::COLON, "`:` and a type (every parameter needs a type)")?;
                let ty = self.type_ref()?;
                params.push(Param {
                    span: name.span.join(ty.span),
                    name: name.text,
                    ty: Some(ty),
                });
            }
            if self.accept(K::COMMA).is_none() {
                break;
            }
        }
        Ok(params)
    }

    fn struct_def(&mut self) -> PResult<StructDef> {
        let keyword = self.advance(); // `struct` or `model`
        let name = self.expect(K::NAME, "a name")?;
        self.expect(K::COLON, "`:`")?;
        self.expect_block_start()?;
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        while !self.at(K::DEDENT) && !self.at(K::EOF) {
            let before = self.pos;
            let result: PResult<()> = (|| {
                if self.at(K::DEF) {
                    methods.push(self.function()?);
                } else if self.at(K::PASS) {
                    self.advance();
                    self.expect_newline()?;
                } else if self.at(K::NAME) {
                    fields.push(self.field()?);
                } else {
                    return Err(self.expected("a field, a method or `pass`", ""));
                }
                Ok(())
            })();
            if let Err(error) = result {
                self.recover(error, before);
            }
        }
        self.expect(K::DEDENT, "the end of the block")?;
        Ok(StructDef {
            decorators: Vec::new(),
            span: keyword.span.join(name.span),
            name: name.text,
            name_span: name.span,
            fields,
            methods,
            is_model: keyword.kind == K::MODEL,
        })
    }

    fn field(&mut self) -> PResult<Field> {
        let name = self.expect(K::NAME, "a field name")?;
        self.expect(K::COLON, "`:` and a type")?;
        let ty = self.type_ref()?;
        let default = if self.accept(K::ASSIGN).is_some() {
            Some(self.expr()?)
        } else {
            None
        };
        self.expect_newline()?;
        Ok(Field {
            span: name.span.join(ty.span),
            name: name.text,
            ty,
            default,
        })
    }

    fn enum_def(&mut self) -> PResult<EnumDef> {
        let keyword = self.advance();
        let name = self.expect(K::NAME, "an enum name")?;
        self.expect(K::COLON, "`:`")?;
        self.expect_block_start()?;
        let mut variants = Vec::new();
        while !self.at(K::DEDENT) && !self.at(K::EOF) {
            let before = self.pos;
            let result: PResult<Variant> = (|| {
                let variant = self.expect(K::NAME, "a variant name")?;
                let mut payload = Vec::new();
                if self.accept(K::LPAREN).is_some() {
                    payload.push(self.type_ref()?);
                    while self.accept(K::COMMA).is_some() {
                        payload.push(self.type_ref()?);
                    }
                    self.expect(K::RPAREN, "`)`")?;
                }
                self.expect_newline()?;
                Ok(Variant {
                    span: variant.span,
                    name: variant.text,
                    payload,
                })
            })();
            match result {
                Ok(v) => variants.push(v),
                Err(error) => self.recover(error, before),
            }
        }
        self.expect(K::DEDENT, "the end of the block")?;
        Ok(EnumDef {
            span: keyword.span.join(name.span),
            name: name.text,
            name_span: name.span,
            variants,
        })
    }

    // ---- types ----

    fn type_ref(&mut self) -> PResult<TypeRef> {
        if self.at(K::NONE) {
            let token = self.advance();
            return Ok(TypeRef {
                span: token.span,
                name: "None".to_string(),
                args: Vec::new(),
            });
        }
        if !self.at(K::NAME) {
            let token = self.peek();
            return Err(Diagnostic::new(
                "E0206",
                "expected a type",
                token.span,
                format!("found {}", Self::describe(token)),
                "",
            ));
        }
        let name = self.advance();
        let mut text = name.text.clone();
        let mut end = name.span;
        while self.at(K::DOT) && self.peek_at(1).kind == K::NAME {
            // a type from a module: geo.Point
            self.advance();
            let part = self.advance();
            text = format!("{text}.{}", part.text);
            end = part.span;
        }
        let mut args = Vec::new();
        if self.accept(K::LBRACKET).is_some() {
            args.push(self.type_arg()?);
            while self.accept(K::COMMA).is_some() {
                args.push(self.type_arg()?);
            }
            end = self.expect(K::RBRACKET, "`]`")?.span;
        }
        Ok(TypeRef {
            span: name.span.join(end),
            name: text,
            args,
        })
    }

    /// `a.b.c`: the parts and the span of the last one.
    fn dotted_name(&mut self, what: &str) -> PResult<(Vec<String>, Span)> {
        let first = self.expect(K::NAME, what)?;
        let mut end = first.span;
        let mut parts = vec![first.text];
        while self.accept(K::DOT).is_some() {
            let part = self.expect(K::NAME, "a name after `.`")?;
            end = part.span;
            parts.push(part.text);
        }
        Ok((parts, end))
    }

    /// `from python import ...`, `from python.x import ...`, `import python.x as y`.
    fn at_python_import(&self) -> bool {
        matches!(self.kind(), K::IMPORT | K::FROM) && self.peek_at(1).text == "python"
    }

    /// Every name becomes a constant of the type `py`, so everything else treats it like one.
    fn python_import(&mut self) -> PResult<Vec<Item>> {
        let start = self.advance();
        let (path, end) = self.dotted_name("a module name")?;
        let module = path[1..].join(".");
        let mut out = Vec::new();
        if start.kind == K::IMPORT {
            if module.is_empty() {
                return Err(Diagnostic::new(
                    "E0306",
                    "a module of Python is missing",
                    end,
                    "this is Python itself",
                    "for example `from python import json`",
                ));
            }
            if self.accept(K::AS).is_none() {
                let last = path.last().cloned().unwrap_or_default();
                return Err(self.expected(
                    "`as`",
                    &format!("give it a name: `import {} as {last}`", path.join(".")),
                ));
            }
            let name = self.expect(K::NAME, "a name for the module")?;
            out.push(self.python_name(&start, &module, "", name));
        } else {
            self.expect(K::IMPORT, "`import`")?;
            loop {
                // `from python.re import match as find`: a word of Scepter needs another name.
                let is_word = keyword(&self.peek().text).is_some() && !self.at(K::NAME);
                if is_word && self.peek_at(1).kind != K::AS {
                    let word = &self.peek().text;
                    let help = format!("give it another name: `import {word} as {word}_`");
                    return Err(self.expected("a name to import", &help));
                }
                let what = if is_word {
                    self.advance()
                } else {
                    self.expect(K::NAME, "a name to import")?
                };
                let name = match self.accept(K::AS) {
                    Some(_) => self.expect(K::NAME, "a name for it")?,
                    None => what.clone(),
                };
                out.push(if module.is_empty() {
                    self.python_name(&start, &what.text, "", name)
                } else {
                    self.python_name(&start, &module, &what.text, name)
                });
                if self.accept(K::COMMA).is_none() {
                    break;
                }
            }
        }
        self.expect_newline()?;
        Ok(out)
    }

    /// `name: py = __py_import(module, what)`
    fn python_name(&mut self, start: &Token, module: &str, what: &str, name: Token) -> Item {
        let span = start.span.join(name.span);
        let text = |s: &str| ExprKind::Str(s.to_string());
        let args = [module, what].map(|s| Arg {
            span,
            name: None,
            value: self.mk(span, text(s)),
        });
        let func = self.mk(span, ExprKind::Name("__py_import".to_string()));
        let value = self.mk(
            span,
            ExprKind::Call {
                func: Box::new(func),
                args: args.to_vec(),
            },
        );
        Item::Const(ConstDef {
            span,
            name_span: name.span,
            name: name.text,
            ty: TypeRef {
                span,
                name: "py".to_string(),
                args: vec![],
            },
            value,
            from_python: true,
        })
    }

    /// What stands in `a[...]`: an expression, several with commas, or a slice.
    fn index(&mut self) -> PResult<Expr> {
        let first = self.index_part()?;
        if !self.at(K::COMMA) {
            return Ok(first);
        }
        let start = first.span;
        let mut items = vec![first];
        while self.accept(K::COMMA).is_some() {
            if self.at(K::RBRACKET) {
                break;
            }
            items.push(self.index_part()?);
        }
        let span = items.last().map_or(start, |e| start.join(e.span));
        Ok(self.mk(span, ExprKind::Tuple(items)))
    }

    fn index_part(&mut self) -> PResult<Expr> {
        let start = self.peek().span;
        let first = if self.at(K::COLON) {
            None
        } else {
            Some(self.expr()?)
        };
        if !self.at(K::COLON) {
            // Without a `:` it was an expression, or this is the error for something else.
            return first.map_or_else(|| self.expr(), Ok);
        }
        let mut end = start;
        let mut parts = vec![first];
        while parts.len() < 3
            && let Some(colon) = self.accept(K::COLON)
        {
            end = colon.span;
            let empty = matches!(self.kind(), K::COLON | K::COMMA | K::RBRACKET);
            let part = if empty { None } else { Some(self.expr()?) };
            end = part.as_ref().map_or(end, |p| p.span);
            parts.push(part);
        }
        parts.resize(3, None);
        Ok(self.mk(start.join(end), ExprKind::Slice(parts)))
    }

    fn import_item(&mut self) -> PResult<Item> {
        let start = self.advance(); // `import` or `from`
        let (path, mut end) = self.dotted_name("a module name")?;
        let mut names = None;
        if start.kind == K::FROM {
            self.expect(K::IMPORT, "`import`")?;
            let first = self.expect(K::NAME, "a name to import")?;
            end = first.span;
            let mut list = vec![first.text];
            while self.accept(K::COMMA).is_some() {
                let name = self.expect(K::NAME, "a name to import")?;
                end = name.span;
                list.push(name.text);
            }
            names = Some(list);
        }
        self.expect_newline()?;
        Ok(Item::Import {
            span: start.span.join(end),
            path,
            names,
        })
    }

    fn type_arg(&mut self) -> PResult<TypeArg> {
        if self.at(K::INT) {
            let token = self.advance();
            return Ok(TypeArg::Int {
                span: token.span,
                value: int_value(&token),
            });
        }
        if let Some(token) = self.accept(K::QUESTION) {
            return Ok(TypeArg::Any { span: token.span });
        }
        if self.at(K::STAR) && self.peek_at(1).kind == K::NAME {
            let star = self.advance();
            let name = self.advance();
            return Ok(TypeArg::Rest {
                span: star.span.join(name.span),
                name: name.text,
            });
        }
        Ok(TypeArg::Type(self.type_ref()?))
    }

    // ---- blocks and statements ----

    /// After a `:` that opens a block: NEWLINE then INDENT.
    fn expect_block_start(&mut self) -> PResult<()> {
        if !self.at(K::NEWLINE) {
            let token = self.peek();
            return Err(Diagnostic::new(
                "E0202",
                "expected an indented block",
                token.span,
                format!("found {} on the same line", Self::describe(token)),
                "put the body on the next line, indented",
            ));
        }
        let newline = self.advance();
        if !self.at(K::INDENT) {
            return Err(Diagnostic::new(
                "E0202",
                "expected an indented block",
                newline.span,
                "the block after this `:` is empty or not indented",
                "indent the body, or write `pass`",
            ));
        }
        self.advance();
        Ok(())
    }

    fn block(&mut self) -> PResult<Vec<Stmt>> {
        self.expect_block_start()?;
        self.nested(|p| {
            let mut stmts = Vec::new();
            while !p.at(K::DEDENT) && !p.at(K::EOF) {
                let before = p.pos;
                match p.statement() {
                    Ok(stmt) => stmts.push(stmt),
                    Err(error) => p.recover(error, before),
                }
            }
            p.expect(K::DEDENT, "the end of the block")?;
            Ok(stmts)
        })
    }

    fn statement(&mut self) -> PResult<Stmt> {
        match self.kind() {
            K::IF => return self.if_stmt(),
            K::WHILE => return self.while_stmt(),
            K::FOR | K::PAR => return self.for_stmt(),
            K::MATCH => return self.match_stmt(),
            K::WITH => {
                let start = self.advance();
                let mut parts = Vec::new();
                loop {
                    let context = self.expr()?;
                    let var = match self.accept(K::AS) {
                        Some(_) => Some(self.expect(K::NAME, "a name after `as`")?),
                        None => None,
                    };
                    parts.push((context, var.map(|t| (t.text, t.span))));
                    if self.accept(K::COMMA).is_none() {
                        break;
                    }
                }
                self.expect(K::COLON, "`:`")?;
                let mut body = self.block()?;
                // `with a, b:` is `with a:` with a `with b:` in it.
                while let Some((context, var)) = parts.pop() {
                    body = vec![Stmt {
                        span: start.span,
                        kind: StmtKind::With { context, var, body },
                    }];
                }
                return Ok(body.remove(0));
            }
            K::TRY => return self.try_stmt(),
            K::COMPTIME => {
                let start = self.advance();
                self.expect(K::COLON, "`:`")?;
                let body = self.block()?;
                return Ok(Stmt {
                    span: start.span,
                    kind: StmtKind::Comptime(body),
                });
            }
            K::INDENT => {
                return Err(Diagnostic::new(
                    "E0203",
                    "unexpected indent",
                    self.peek().span,
                    "this line is indented for no reason",
                    "",
                ));
            }
            K::IMPORT | K::FROM => {
                return Err(Diagnostic::new(
                    "E0209",
                    "imports are only allowed at the top level",
                    self.peek().span,
                    "move it to the top of the file",
                    "",
                ));
            }
            K::DEF | K::STRUCT | K::ENUM | K::MODEL => {
                return Err(Diagnostic::new(
                    "E0209",
                    "nested definitions are not supported yet",
                    self.peek().span,
                    "define it at the top level of the file",
                    "",
                ));
            }
            _ => {}
        }
        let stmt = self.simple_statement()?;
        self.expect_newline()?;
        Ok(stmt)
    }

    fn simple_statement(&mut self) -> PResult<Stmt> {
        let token = self.peek().clone();
        let simple = |kind| Stmt {
            span: token.span,
            kind,
        };
        match token.kind {
            K::PASS => {
                self.advance();
                return Ok(simple(StmtKind::Pass));
            }
            K::BREAK => {
                self.advance();
                return Ok(simple(StmtKind::Break));
            }
            K::CONTINUE => {
                self.advance();
                return Ok(simple(StmtKind::Continue));
            }
            K::RETURN => {
                self.advance();
                if self.at(K::NEWLINE) {
                    return Ok(simple(StmtKind::Return(None)));
                }
                let value = self.expr()?;
                return Ok(Stmt {
                    span: token.span.join(value.span),
                    kind: StmtKind::Return(Some(value)),
                });
            }
            _ => {}
        }

        let expr = self.expr()?;
        if self.at(K::ASSIGN) {
            self.check_target(&expr)?;
            self.advance();
            let value = self.expr()?;
            return Ok(Stmt {
                span: expr.span.join(value.span),
                kind: StmtKind::Assign {
                    target: expr,
                    annotation: None,
                    value,
                },
            });
        }
        if self.at(K::COLON) {
            // `x: T = value`, a declaration with a type
            if !matches!(expr.kind, ExprKind::Name(_)) {
                return Err(Diagnostic::new(
                    "E0204",
                    "invalid assignment target",
                    expr.span,
                    "only a name can have a type",
                    "",
                ));
            }
            self.advance();
            let annotation = self.type_ref()?;
            self.expect(K::ASSIGN, "`=` and a value")?;
            let value = self.expr()?;
            return Ok(Stmt {
                span: expr.span.join(value.span),
                kind: StmtKind::Assign {
                    target: expr,
                    annotation: Some(annotation),
                    value,
                },
            });
        }
        if let Some(op) = aug_op(self.kind()) {
            self.check_target(&expr)?;
            self.advance();
            let value = self.expr()?;
            return Ok(Stmt {
                span: expr.span.join(value.span),
                kind: StmtKind::AugAssign {
                    op,
                    target: expr,
                    value,
                },
            });
        }
        Ok(Stmt {
            span: expr.span,
            kind: StmtKind::Expr(expr),
        })
    }

    fn check_target(&self, expr: &Expr) -> PResult<()> {
        match expr.kind {
            ExprKind::Name(_) | ExprKind::Index { .. } | ExprKind::Attribute { .. } => Ok(()),
            _ => Err(Diagnostic::new(
                "E0204",
                "invalid assignment target",
                expr.span,
                "you can only assign to a name, an item `xs[i]` or a field `p.x`",
                "",
            )),
        }
    }

    fn if_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance(); // `if` or `elif`
        let cond = self.expr()?;
        self.expect(K::COLON, "`:`")?;
        let body = self.block()?;
        let mut orelse = Vec::new();
        if self.at(K::ELIF) {
            orelse = vec![self.if_stmt()?]; // an elif is an If nested in the else part
        } else if self.accept(K::ELSE).is_some() {
            self.expect(K::COLON, "`:`")?;
            orelse = self.block()?;
        }
        Ok(Stmt {
            span: start.span,
            kind: StmtKind::If { cond, body, orelse },
        })
    }

    fn while_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance();
        let cond = self.expr()?;
        self.expect(K::COLON, "`:`")?;
        let body = self.block()?;
        Ok(Stmt {
            span: start.span,
            kind: StmtKind::While { cond, body },
        })
    }

    fn for_stmt(&mut self) -> PResult<Stmt> {
        let start = self.peek().span;
        let parallel = self.accept(K::PAR).is_some();
        self.expect(K::FOR, "`for`")?;
        let var = self.expect(K::NAME, "a loop variable name")?;
        self.expect(K::IN, "`in`")?;
        let iterable = self.expr()?;
        self.expect(K::COLON, "`:`")?;
        let body = self.block()?;
        Ok(Stmt {
            span: start,
            kind: StmtKind::For {
                var: var.text,
                var_span: var.span,
                iterable,
                body,
                parallel,
            },
        })
    }

    /// `try:` with one `except PyError as e:`. Errors of the program itself cannot be caught, so there is nothing else to name.
    fn try_stmt(&mut self) -> PResult<Stmt> {
        const HELP: &str = "`except PyError as e:` catches every exception of Python, and `e.kind` says which one it is; what else can fail returns a `Result`";
        let start = self.advance();
        self.uses_try.get_or_insert(start.span);
        self.expect(K::COLON, "`:`")?;
        let body = self.block()?;
        let other = |t: &Token, title: &str| {
            Diagnostic::new(
                "E0201",
                title,
                t.span,
                "only `except PyError` can stand here",
                HELP,
            )
        };
        let except = self.peek().clone();
        if except.kind != K::EXCEPT {
            return Err(other(&except, "a `try` without `except PyError`"));
        }
        self.advance();
        let what = self.peek().clone();
        if what.kind != K::NAME || what.text != "PyError" {
            let title = match what.kind {
                K::COLON => "`except` has to say what it catches".to_string(),
                _ => format!("`except {}` is not possible", what.text),
            };
            return Err(other(&what, &title));
        }
        self.advance();
        let var = match self.accept(K::AS) {
            Some(_) => Some(self.expect(K::NAME, "a name after `as`")?),
            None => None,
        };
        self.expect(K::COLON, "`:`")?;
        let handler = self.block()?;
        let after = self.peek().clone();
        if after.kind == K::EXCEPT {
            return Err(other(&after, "a second `except`"));
        }
        let is_finally = after.text == "finally" && self.peek_at(1).kind == K::COLON;
        if after.kind == K::ELSE || is_finally {
            let title = format!("a `try` has no `{}`", after.text);
            return Err(other(&after, &title));
        }
        Ok(Stmt {
            span: start.span,
            kind: StmtKind::Try {
                body,
                var: var.map(|t| (t.text, t.span)),
                handler,
            },
        })
    }

    fn match_stmt(&mut self) -> PResult<Stmt> {
        let start = self.advance();
        let subject = self.expr()?;
        self.expect(K::COLON, "`:`")?;
        self.expect_block_start()?;
        let mut cases = Vec::new();
        while !self.at(K::DEDENT) && !self.at(K::EOF) {
            let before = self.pos;
            let result: PResult<Case> = (|| {
                let case = self.expect(K::CASE, "`case`")?;
                let pattern = self.pattern()?;
                self.expect(K::COLON, "`:`")?;
                let body = self.block()?;
                Ok(Case {
                    span: case.span,
                    pattern,
                    body,
                })
            })();
            match result {
                Ok(case) => cases.push(case),
                Err(error) => self.recover(error, before),
            }
        }
        self.expect(K::DEDENT, "the end of the block")?;
        if cases.is_empty() && self.errors.is_empty() {
            return Err(Diagnostic::new(
                "E0201",
                "expected `case`",
                start.span,
                "a `match` needs at least one `case`",
                "",
            ));
        }
        Ok(Stmt {
            span: start.span,
            kind: StmtKind::Match { subject, cases },
        })
    }

    // ---- patterns ----

    fn pattern(&mut self) -> PResult<Pattern> {
        let token = self.peek().clone();
        if matches!(
            token.kind,
            K::INT | K::STRING | K::TRUE | K::FALSE | K::MINUS
        ) {
            let value = self.literal_pattern_value()?;
            return Ok(Pattern {
                span: token.span,
                kind: PatternKind::Literal(value),
            });
        }
        if token.kind != K::NAME {
            return Err(Diagnostic::new(
                "E0207",
                "invalid pattern",
                token.span,
                format!("found {}", Self::describe(&token)),
                "use `_`, a literal, a name, or a variant like `Circle(r)`",
            ));
        }
        let first = self.advance();
        if !self.at(K::DOT) && !self.at(K::LPAREN) {
            let kind = if first.text == "_" {
                PatternKind::Wildcard
            } else {
                PatternKind::Name(first.text)
            };
            return Ok(Pattern {
                span: first.span,
                kind,
            });
        }
        let mut enum_name = None;
        let mut variant = first.clone();
        if self.accept(K::DOT).is_some() {
            enum_name = Some(first.text.clone());
            variant = self.expect(K::NAME, "a variant name")?;
        }
        let mut bindings = Vec::new();
        let mut end = variant.span;
        if self.accept(K::LPAREN).is_some() {
            while !self.at(K::RPAREN) {
                let bind = self.expect(K::NAME, "a name or `_`")?;
                bindings.push(if bind.text == "_" {
                    None
                } else {
                    Some(bind.text)
                });
                if self.accept(K::COMMA).is_none() {
                    break;
                }
            }
            end = self.expect(K::RPAREN, "`)`")?.span;
        }
        Ok(Pattern {
            span: first.span.join(end),
            kind: PatternKind::Variant {
                enum_name,
                variant: variant.text,
                bindings,
            },
        })
    }

    fn literal_pattern_value(&mut self) -> PResult<Expr> {
        let token = self.advance();
        match token.kind {
            K::MINUS => {
                let number = self.expect(K::INT, "a number after `-`")?;
                let lit = self.mk(
                    number.span,
                    ExprKind::Int {
                        value: int_value(&number),
                        suffix: number.suffix.clone(),
                    },
                );
                Ok(self.mk(
                    token.span.join(number.span),
                    ExprKind::Unary {
                        op: UnOp::Neg,
                        operand: Box::new(lit),
                    },
                ))
            }
            K::INT => Ok(self.mk(
                token.span,
                ExprKind::Int {
                    value: int_value(&token),
                    suffix: token.suffix.clone(),
                },
            )),
            K::STRING => Ok(self.mk(token.span, ExprKind::Str(str_value(&token)))),
            _ => Ok(self.mk(token.span, ExprKind::Bool(token.kind == K::TRUE))),
        }
    }

    // ---- expressions, loosest binding first ----

    fn expr(&mut self) -> PResult<Expr> {
        self.nested(|p| p.pipe())
    }

    /// `left |> right`: `x |> f` is `f(x)` and `x |> f(y)` is `f(x, y)`.
    fn pipe(&mut self) -> PResult<Expr> {
        let mut left = self.ternary()?;
        while self.at(K::PIPEGT) {
            self.advance();
            let right = self.ternary()?;
            let span = left.span.join(right.span);
            let first = Arg {
                span: left.span,
                name: None,
                value: left,
            };
            left = match right.kind {
                ExprKind::Call { func, args } => {
                    let mut all = vec![first];
                    all.extend(args);
                    self.mk(span, ExprKind::Call { func, args: all })
                }
                _ => self.mk(
                    span,
                    ExprKind::Call {
                        func: Box::new(right),
                        args: vec![first],
                    },
                ),
            };
        }
        Ok(left)
    }

    /// `then if cond else otherwise`, right-associative in the else branch.
    fn ternary(&mut self) -> PResult<Expr> {
        let then = self.binary(BP_OR)?;
        if self.accept(K::IF).is_some() {
            let cond = self.binary(BP_OR)?;
            self.expect(
                K::ELSE,
                "`else` (a conditional expression needs both branches)",
            )?;
            let otherwise = self.nested(|p| p.ternary())?;
            let span = then.span.join(otherwise.span);
            return Ok(self.mk(
                span,
                ExprKind::Ternary {
                    cond: Box::new(cond),
                    then: Box::new(then),
                    otherwise: Box::new(otherwise),
                },
            ));
        }
        Ok(then)
    }

    /// Pratt loop: parse an operand, then keep consuming binary operators that bind at least as
    /// tightly as `min_bp`. All binary operators are left-associative; comparisons cannot chain.
    fn binary(&mut self, min_bp: u8) -> PResult<Expr> {
        let mut left = if self.at(K::NOT) && min_bp <= BP_NOT {
            let op = self.advance();
            let operand = self.nested(|p| p.binary(BP_NOT))?;
            let span = op.span.join(operand.span);
            self.mk(
                span,
                ExprKind::Unary {
                    op: UnOp::Not,
                    operand: Box::new(operand),
                },
            )
        } else {
            self.unary()?
        };
        while let Some((bp, op)) = infix(self.kind()) {
            if bp < min_bp {
                break;
            }
            self.advance();
            let right = self.binary(bp + 1)?;
            let span = left.span.join(right.span);
            left = self.mk(
                span,
                ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            );
            if bp == BP_CMP && is_comparison(self.kind()) {
                // a < b < c
                return Err(Diagnostic::new(
                    "E0205",
                    "comparison operators cannot be chained",
                    self.peek().span,
                    "compare two values at a time",
                    "use `and`, for example `a < b and b < c`",
                ));
            }
        }
        Ok(left)
    }

    fn unary(&mut self) -> PResult<Expr> {
        if self.at(K::MINUS) || self.at(K::TILDE) {
            let op = self.advance();
            let operand = self.nested(|p| p.unary())?; // recursion allows `--x`
            let span = op.span.join(operand.span);
            let which = if op.kind == K::MINUS {
                UnOp::Neg
            } else {
                UnOp::BitNot
            };
            return Ok(self.mk(
                span,
                ExprKind::Unary {
                    op: which,
                    operand: Box::new(operand),
                },
            ));
        }
        self.power()
    }

    fn power(&mut self) -> PResult<Expr> {
        let base = self.postfix()?;
        if self.at(K::STARSTAR) {
            self.advance();
            // The right side is a whole `unary`: that makes ** right-associative
            // (2 ** 3 ** 2 is 2 ** (3 ** 2)) and lets the exponent start with a minus sign.
            let exponent = self.nested(|p| p.unary())?;
            let span = base.span.join(exponent.span);
            return Ok(self.mk(
                span,
                ExprKind::Binary {
                    op: BinOp::Pow,
                    left: Box::new(base),
                    right: Box::new(exponent),
                },
            ));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut node = self.atom()?;
        loop {
            if self.at(K::LPAREN) {
                node = self.call(node)?;
            } else if self.at(K::LBRACKET) {
                self.advance();
                let index = self.index()?;
                let end = self.expect(K::RBRACKET, "`]`")?;
                let span = node.span.join(end.span);
                node = self.mk(
                    span,
                    ExprKind::Index {
                        obj: Box::new(node),
                        index: Box::new(index),
                    },
                );
            } else if self.at(K::DOT) {
                self.advance();
                let name = self.expect(K::NAME, "a field or method name after `.`")?;
                let span = node.span.join(name.span);
                node = self.mk(
                    span,
                    ExprKind::Attribute {
                        obj: Box::new(node),
                        name: name.text,
                        name_span: name.span,
                    },
                );
            } else {
                return Ok(node);
            }
        }
    }

    /// What is between the brackets of a call.
    fn args(&mut self) -> PResult<Vec<Arg>> {
        let mut args = Vec::new();
        while !self.at(K::RPAREN) {
            if self.at(K::NAME) && self.peek_at(1).kind == K::ASSIGN {
                // a keyword argument
                let name = self.advance();
                self.advance();
                let value = self.expr()?;
                args.push(Arg {
                    span: name.span.join(value.span),
                    name: Some(name.text),
                    value,
                });
            } else {
                let value = self.expr()?;
                args.push(Arg {
                    span: value.span,
                    name: None,
                    value,
                });
            }
            if self.accept(K::COMMA).is_none() {
                break;
            }
        }
        Ok(args)
    }

    fn call(&mut self, func: Expr) -> PResult<Expr> {
        self.expect(K::LPAREN, "`(`")?;
        let args = self.args()?;
        let end = self.expect(K::RPAREN, "`)` to close the call")?;
        let span = func.span.join(end.span);
        Ok(self.mk(
            span,
            ExprKind::Call {
                func: Box::new(func),
                args,
            },
        ))
    }

    fn atom(&mut self) -> PResult<Expr> {
        let token = self.peek().clone();
        match token.kind {
            K::INT => {
                self.advance();
                Ok(self.mk(
                    token.span,
                    ExprKind::Int {
                        value: int_value(&token),
                        suffix: token.suffix.clone(),
                    },
                ))
            }
            K::FLOAT => {
                self.advance();
                let value = match token.value {
                    TokenValue::Float(f) => f,
                    _ => 0.0,
                };
                Ok(self.mk(
                    token.span,
                    ExprKind::Float {
                        value,
                        suffix: token.suffix.clone(),
                    },
                ))
            }
            K::STRING => {
                self.advance();
                Ok(self.mk(token.span, ExprKind::Str(str_value(&token))))
            }
            K::TRUE | K::FALSE => {
                self.advance();
                Ok(self.mk(token.span, ExprKind::Bool(token.kind == K::TRUE)))
            }
            K::NONE => {
                self.advance();
                Ok(self.mk(token.span, ExprKind::None))
            }
            K::NAME => {
                self.advance();
                Ok(self.mk(token.span, ExprKind::Name(token.text.clone())))
            }
            K::LPAREN => {
                self.advance();
                let inner = self.expr()?;
                self.expect(K::RPAREN, "`)`")?;
                Ok(inner)
            }
            K::LBRACKET => {
                self.advance();
                let mut items = Vec::new();
                while !self.at(K::RBRACKET) {
                    items.push(self.expr()?);
                    if self.accept(K::COMMA).is_none() {
                        break;
                    }
                }
                let end = self.expect(K::RBRACKET, "`]`")?;
                Ok(self.mk(token.span.join(end.span), ExprKind::List(items)))
            }
            K::LBRACE => Err(Diagnostic::new(
                "E0209",
                "dictionary and set literals are not supported yet",
                token.span,
                "there is no `{ }` syntax in v0",
                "",
            )),
            K::AS => Err(self.expected("an expression", "")),
            _ => Err(Diagnostic::new(
                "E0201",
                "expected an expression",
                token.span,
                format!("found {}", Self::describe(&token)),
                "",
            )),
        }
    }
}

fn int_value(token: &Token) -> u128 {
    match token.value {
        TokenValue::Int(v) => v,
        _ => 0,
    }
}

fn str_value(token: &Token) -> String {
    match &token.value {
        TokenValue::Str(s) => s.clone(),
        _ => String::new(),
    }
}

/// What is at the top level of a file, in order.
enum Part {
    Item(Item),
    Stmt(Stmt),
}

/// The names that statements assign, and those of loops and patterns.
pub fn assigned(stmts: &[Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match &s.kind {
            StmtKind::Assign { target, .. } | StmtKind::AugAssign { target, .. } => {
                if let ExprKind::Name(n) = &target.kind {
                    out.insert(n.clone());
                }
            }
            StmtKind::If { body, orelse, .. } => {
                assigned(body, out);
                assigned(orelse, out);
            }
            StmtKind::With { var, body, .. } => {
                out.extend(var.iter().map(|v| v.0.clone()));
                assigned(body, out);
            }
            StmtKind::Try { body, var, handler } => {
                assigned(body, out);
                out.extend(var.iter().map(|(name, _)| name.clone()));
                assigned(handler, out);
            }
            StmtKind::While { body, .. } | StmtKind::Comptime(body) => assigned(body, out),
            StmtKind::For { var, body, .. } => {
                out.insert(var.clone());
                assigned(body, out);
            }
            StmtKind::Match { cases, .. } => {
                for c in cases {
                    match &c.pattern.kind {
                        PatternKind::Name(n) => {
                            out.insert(n.clone());
                        }
                        PatternKind::Variant { bindings, .. } => {
                            out.extend(bindings.iter().flatten().cloned());
                        }
                        _ => {}
                    }
                    assigned(&c.body, out);
                }
            }
            _ => {}
        }
    }
}

/// A number or a text, calculated from others: it is the same whenever it is computed.
fn is_plain(e: &Expr, constants: &HashSet<String>) -> bool {
    match &e.kind {
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::None => true,
        ExprKind::Name(n) => constants.contains(n) || n == "Nothing",
        ExprKind::Unary { operand, .. } => is_plain(operand, constants),
        ExprKind::Binary { left, right, .. } => {
            is_plain(left, constants) && is_plain(right, constants)
        }
        _ => false,
    }
}
