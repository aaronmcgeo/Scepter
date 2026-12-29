//! AST node types: the tree the parser builds and the checker and the lowering walk.
//!
//! The nodes mirror the grammar in docs/syntax-spec-v0.md (and the prototype's `ast.py`) one to
//! one. Every node carries a `Span`. Every expression also has an `ExprId`, a number unique in the
//! file: the type checker records the type of each expression in a table indexed by that id, so the
//! tree itself stays immutable.

use crate::source::Span;

/// A number unique to each expression in a file, used to index side tables (types, constants).
pub type ExprId = u32;

// ---- types written in the source ----

/// A type as written: `i64`, `list[i64]`, `Tensor[f32, B, 784]`, `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeRef {
    pub span: Span,
    pub name: String,
    pub args: Vec<TypeArg>,
}

/// An argument of a written type: another type, or an integer such as the `784` in
/// `Tensor[f32, 784]`.
#[derive(Clone, Debug, PartialEq)]
pub enum TypeArg {
    Type(TypeRef),
    Int {
        span: Span,
        value: u128,
    },
    /// `?`: a size known only at run time.
    Any {
        span: Span,
    },
    /// `*S`: any number of dimensions.
    Rest {
        span: Span,
        name: String,
    },
}

impl TypeArg {
    pub fn span(&self) -> Span {
        match self {
            TypeArg::Type(t) => t.span,
            TypeArg::Int { span, .. } | TypeArg::Any { span } | TypeArg::Rest { span, .. } => *span,
        }
    }
}

// ---- expressions ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    BitNot,
    Not,
}

impl UnOp {
    pub fn symbol(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::BitNot => "~",
            UnOp::Not => "not",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    MatMul,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::FloorDiv => "//",
            BinOp::Mod => "%",
            BinOp::Pow => "**",
            BinOp::MatMul => "@",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
        }
    }

    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub id: ExprId,
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Int {
        value: u128,
        suffix: String,
    },
    Float {
        value: f64,
        suffix: String,
    },
    Str(String),
    Bool(bool),
    None,
    Name(String),
    List(Vec<Expr>),
    /// `1, 2` in `a[1, 2]`, for objects of Python and for `dict[str, i64](x)`.
    Tuple(Vec<Expr>),
    /// `1:3` or `::2` in `a[1:3]`: from, to and step, for objects of Python.
    Slice(Vec<Option<Expr>>),
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    /// Arithmetic, bitwise, comparison, `@`, and the short-circuit `and` / `or`.
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// `then if cond else otherwise`
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Call {
        func: Box<Expr>,
        args: Vec<Arg>,
    },
    Index {
        obj: Box<Expr>,
        index: Box<Expr>,
    },
    /// Field access or method name: `p.x`.
    Attribute {
        obj: Box<Expr>,
        name: String,
        name_span: Span,
    },
}

/// One argument of a call. `name` is set for `Point(x=1.0)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    pub span: Span,
    pub name: Option<String>,
    pub value: Expr,
}

// ---- patterns (in `match`) ----

#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub span: Span,
    pub kind: PatternKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PatternKind {
    /// `_`
    Wildcard,
    /// An int, string or bool literal (a negative number is `Unary(Neg, Int)`).
    Literal(Expr),
    /// A lone name: a variant with no payload (`Nothing`) or a binding of the whole value. The
    /// checker decides which, using the type being matched.
    Name(String),
    /// `Circle(r)` or `Shape.Rect(w, h)`. `bindings` holds a name, or None for `_`.
    Variant {
        enum_name: Option<String>,
        variant: String,
        bindings: Vec<Option<String>>,
    },
}

// ---- statements ----

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Expr(Expr),
    /// `target = value`, or `target: annotation = value` (a declaration).
    Assign {
        target: Expr,
        annotation: Option<TypeRef>,
        value: Expr,
    },
    /// `target += value`. `op` is the operator without the `=`.
    AugAssign {
        op: BinOp,
        target: Expr,
        value: Expr,
    },
    Pass,
    Break,
    Continue,
    Return(Option<Expr>),
    /// An `elif` is an `If` nested as the only statement of `orelse`.
    If {
        cond: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    For {
        var: String,
        var_span: Span,
        iterable: Expr,
        body: Vec<Stmt>,
        parallel: bool,
    },
    Match {
        subject: Expr,
        cases: Vec<Case>,
    },
    Comptime(Vec<Stmt>),
    /// `with open_it() as f:`, and `with orb.step():`. Several contexts are blocks inside of each other.
    With {
        context: Expr,
        var: Option<(String, Span)>,
        body: Vec<Stmt>,
    },
    /// `try:` and `except PyError as e:`, for exceptions of Python.
    Try {
        body: Vec<Stmt>,
        var: Option<(String, Span)>,
        handler: Vec<Stmt>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub span: Span,
    pub pattern: Pattern,
    pub body: Vec<Stmt>,
}

// ---- definitions ----

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub span: Span,
    pub name: String,
    /// None for `self`.
    pub ty: Option<TypeRef>,
}

/// `@export`, above a function or a struct.
#[derive(Clone, Debug, PartialEq)]
pub struct Decorator {
    pub span: Span,
    pub name: String,
    pub args: Vec<Arg>,
}

/// Is there `@export` among them?
fn has_export(all: &[Decorator]) -> bool {
    all.iter().any(|d| d.name == "export")
}

impl FuncDef {
    pub fn is_exported(&self) -> bool {
        has_export(&self.decorators)
    }
}

impl StructDef {
    pub fn is_exported(&self) -> bool {
        has_export(&self.decorators)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncDef {
    pub decorators: Vec<Decorator>,
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    /// None means `-> None`.
    pub ret: Option<TypeRef>,
    pub body: Vec<Stmt>,
    /// A `main` that nobody has written: the statements at the top level of the file, in order (DQ-75).
    pub top_level: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub span: Span,
    pub name: String,
    pub ty: TypeRef,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructDef {
    pub decorators: Vec<Decorator>,
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub fields: Vec<Field>,
    pub methods: Vec<FuncDef>,
    pub is_model: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub span: Span,
    pub name: String,
    pub payload: Vec<TypeRef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumDef {
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConstDef {
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub ty: TypeRef,
    pub value: Expr,
    /// `from python import numpy as np` is the constant `np: py = __py_import("numpy", "")`.
    pub from_python: bool,
}

impl ConstDef {
    /// `from python.os import path`: `os.path`.
    pub fn python_module(&self) -> Option<String> {
        let ExprKind::Call { args, .. } = &self.value.kind else {
            return None;
        };
        let part = |a: &Arg| match &a.value.kind {
            ExprKind::Str(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        let parts: Vec<String> = args.iter().filter_map(part).collect();
        self.from_python.then(|| parts.join("."))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// `import a.b` (`names` is None) or `from a.b import x, y`.
    Import {
        span: Span,
        path: Vec<String>,
        names: Option<Vec<String>>,
    },
    Func(FuncDef),
    Struct(StructDef),
    Enum(EnumDef),
    Const(ConstDef),
}

impl Item {
    pub fn span(&self) -> Span {
        match self {
            Item::Import { span, .. } => *span,
            Item::Func(f) => f.span,
            Item::Struct(s) => s.span,
            Item::Enum(e) => e.span,
            Item::Const(c) => c.span,
        }
    }
}

/// A whole source file.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub span: Span,
    pub items: Vec<Item>,
    /// How many expression ids were handed out (ids are `0..expr_count`).
    pub expr_count: u32,
}

// ---- walking the tree ----

/// Call `f` on every expression of the module, parents before children, in source order.
pub fn walk_exprs(module: &Module, f: &mut impl FnMut(&Expr)) {
    for item in &module.items {
        match item {
            Item::Func(func) => walk_func(func, f),
            Item::Struct(s) => {
                for field in &s.fields {
                    if let Some(d) = &field.default {
                        walk_expr(d, f);
                    }
                }
                for m in &s.methods {
                    walk_func(m, f);
                }
            }
            Item::Enum(_) | Item::Import { .. } => {}
            Item::Const(c) => walk_expr(&c.value, f),
        }
    }
}

fn walk_func(func: &FuncDef, f: &mut impl FnMut(&Expr)) {
    walk_stmts(&func.body, f);
}

pub fn walk_stmts(stmts: &[Stmt], f: &mut impl FnMut(&Expr)) {
    for s in stmts {
        match &s.kind {
            StmtKind::Expr(e) => walk_expr(e, f),
            StmtKind::Assign { target, value, .. } | StmtKind::AugAssign { target, value, .. } => {
                walk_expr(target, f);
                walk_expr(value, f);
            }
            StmtKind::Return(Some(e)) => walk_expr(e, f),
            StmtKind::If { cond, body, orelse } => {
                walk_expr(cond, f);
                walk_stmts(body, f);
                walk_stmts(orelse, f);
            }
            StmtKind::While { cond, body } => {
                walk_expr(cond, f);
                walk_stmts(body, f);
            }
            StmtKind::For { iterable, body, .. } => {
                walk_expr(iterable, f);
                walk_stmts(body, f);
            }
            StmtKind::Match { subject, cases } => {
                walk_expr(subject, f);
                for c in cases {
                    if let PatternKind::Literal(e) = &c.pattern.kind {
                        walk_expr(e, f);
                    }
                    walk_stmts(&c.body, f);
                }
            }
            StmtKind::Comptime(body) => walk_stmts(body, f),
            StmtKind::With { context, body, .. } => {
                walk_expr(context, f);
                walk_stmts(body, f);
            }
            StmtKind::Try { body, handler, .. } => {
                walk_stmts(body, f);
                walk_stmts(handler, f);
            }
            StmtKind::Return(None) | StmtKind::Pass | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

pub fn walk_expr(e: &Expr, f: &mut impl FnMut(&Expr)) {
    f(e);
    match &e.kind {
        ExprKind::List(items) | ExprKind::Tuple(items) => {
            items.iter().for_each(|i| walk_expr(i, f));
        }
        ExprKind::Slice(parts) => parts.iter().flatten().for_each(|i| walk_expr(i, f)),
        ExprKind::Unary { operand, .. } => walk_expr(operand, f),
        ExprKind::Binary { left, right, .. } => {
            walk_expr(left, f);
            walk_expr(right, f);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            walk_expr(cond, f);
            walk_expr(then, f);
            walk_expr(otherwise, f);
        }
        ExprKind::Call { func, args } => {
            walk_expr(func, f);
            args.iter().for_each(|a| walk_expr(&a.value, f));
        }
        ExprKind::Index { obj, index } => {
            walk_expr(obj, f);
            walk_expr(index, f);
        }
        ExprKind::Attribute { obj, .. } => walk_expr(obj, f),
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::None
        | ExprKind::Name(_) => {}
    }
}
