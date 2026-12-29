//! Debug printers for `--dump-tokens` and `--dump-ast`.
//!
//! The text is byte-for-byte the output of the prototype's `python -m scepter_proto tokens|ast`.
//! That is deliberate: it lets a test run both front ends on any file and compare the two texts,
//! which checks the lexer and the parser against the reference without a hand-written oracle.

use crate::ast::{
    Arg, Case, ConstDef, Decorator, EnumDef, Expr, ExprKind, Field, FuncDef, Item, Module, Param,
    Pattern, PatternKind, Stmt, StmtKind, StructDef, TypeArg, TypeRef, Variant,
};
use crate::pyrepr::{repr_float, repr_str};
use crate::tokens::Token;

/// One token per line: `line:col  KIND  'text'`.
pub fn dump_tokens(tokens: &[Token]) -> String {
    let rows: Vec<String> = tokens
        .iter()
        .map(|t| {
            let text = if t.text.is_empty() {
                String::new()
            } else {
                repr_str(&t.text)
            };
            format!(
                "{}:{:<4} {:<10} {}",
                t.span.line,
                t.span.col,
                t.kind.name(),
                text
            )
            .trim_end()
            .to_string()
        })
        .collect();
    rows.join("\n")
}

/// A value in the dump: a node with named fields, a list, or a scalar.
enum V {
    Node(&'static str, Vec<(&'static str, V)>),
    List(Vec<V>),
    /// A string value (shown with Python's `repr` in the AST dump).
    Str(String),
    /// An int, float or bool, already in Python repr form.
    Scalar(String),
    /// Python's `None`.
    Null,
}

fn s(text: &str) -> V {
    V::Str(text.to_string())
}

fn opt_s(text: &Option<String>) -> V {
    match text {
        Some(t) => s(t),
        None => V::Null,
    }
}

fn boolean(b: bool) -> V {
    V::Scalar(if b { "True" } else { "False" }.to_string())
}

fn list<T>(items: &[T], f: impl Fn(&T) -> V) -> V {
    V::List(items.iter().map(f).collect())
}

fn opt<T>(item: &Option<T>, f: impl Fn(&T) -> V) -> V {
    match item {
        Some(i) => f(i),
        None => V::Null,
    }
}

/// The tree as indented text: node name, then one line per field. Spans are left out.
pub fn dump_ast(module: &Module) -> String {
    render(&module_v(module), 0)
}

/// The scalar's text in the AST dump, or None for a node or a list.
fn scalar_text(v: &V) -> Option<String> {
    match v {
        V::Str(text) => Some(repr_str(text)),
        V::Scalar(text) => Some(text.clone()),
        V::Null => Some("None".to_string()),
        _ => None,
    }
}

fn render(v: &V, indent: usize) -> String {
    let pad = "  ".repeat(indent);
    if let Some(text) = scalar_text(v) {
        return format!("{pad}{text}");
    }
    match v {
        V::List(items) => {
            if items.is_empty() {
                return format!("{pad}[]");
            }
            items
                .iter()
                .map(|i| render(i, indent))
                .collect::<Vec<_>>()
                .join(
                    "
",
                )
        }
        V::Node(name, fields) => {
            let mut lines = vec![format!("{pad}{name}")];
            for (field, value) in fields {
                match scalar_text(value) {
                    Some(text) => lines.push(format!("{pad}  {field}: {text}")),
                    None => {
                        lines.push(format!("{pad}  {field}:"));
                        lines.push(render(value, indent + 2));
                    }
                }
            }
            lines.join(
                "
",
            )
        }
        _ => String::new(),
    }
}

/// The tree on one line, like a Lisp expression: `(Binary + (IntLit 1) (IntLit 2))`. Compact and
/// span-free, so tests can compare the shape of a tree with a short string. Names and operators
/// print as plain words, `None` as `_`, and empty strings (a missing suffix) are left out.
pub fn sexp(module: &Module) -> String {
    sexp_v(&module_v(module))
}

fn sexp_v(v: &V) -> String {
    match v {
        V::List(items) => {
            format!(
                "[{}]",
                items.iter().map(sexp_v).collect::<Vec<_>>().join(" ")
            )
        }
        V::Node(name, fields) => {
            let mut parts = vec![(*name).to_string()];
            for (_, value) in fields {
                if matches!(value, V::Str(t) if t.is_empty()) {
                    continue;
                }
                parts.push(sexp_v(value));
            }
            format!("({})", parts.join(" "))
        }
        V::Str(text) => {
            let plain = !text.is_empty()
                && !text.chars().any(|c| {
                    " ()[]\"'
"
                    .contains(c)
                });
            if plain { text.clone() } else { repr_str(text) }
        }
        V::Scalar(text) => text.clone(),
        V::Null => "_".to_string(),
    }
}

/// The shape of one expression, as an s-expression string (used by the parser tests).
pub fn sexp_expr(e: &Expr) -> String {
    sexp_v(&expr_v(e))
}

/// The shape of a top-level item, as an s-expression string.
pub fn sexp_item(item: &Item) -> String {
    sexp_v(&item_v(item))
}

/// The shape of a written type, as an s-expression string.
pub fn sexp_type(t: &TypeRef) -> String {
    sexp_v(&type_v(t))
}

/// The shape of a list of statements, as an s-expression string.
pub fn sexp_stmts(stmts: &[Stmt]) -> String {
    sexp_v(&list(stmts, stmt_v))
}

fn module_v(m: &Module) -> V {
    V::Node("Module", vec![("items", list(&m.items, item_v))])
}

fn item_v(item: &Item) -> V {
    match item {
        Item::Import { path, names, .. } => V::Node(
            "Import",
            vec![
                ("path", list(path, |p| s(p))),
                ("names", opt(names, |ns| list(ns, |n| s(n)))),
            ],
        ),
        Item::Func(f) => func_v(f),
        Item::Struct(st) => struct_v(st),
        Item::Enum(e) => enum_v(e),
        Item::Const(c) => const_v(c),
    }
}

fn type_v(t: &TypeRef) -> V {
    V::Node(
        "TypeRef",
        vec![
            ("name", s(&t.name)),
            (
                "args",
                list(&t.args, |a| match a {
                    TypeArg::Type(t) => type_v(t),
                    TypeArg::Any { .. } => V::Node("AnyDim", vec![]),
                    TypeArg::Rest { name, .. } => {
                        V::Node("RestDim", vec![("name", V::Scalar(name.clone()))])
                    }
                    TypeArg::Int { value, .. } => {
                        V::Node("IntDim", vec![("value", V::Scalar(value.to_string()))])
                    }
                }),
            ),
        ],
    )
}

fn func_v(f: &FuncDef) -> V {
    let mut parts = vec![
        ("name", s(&f.name)),
        ("params", list(&f.params, param_v)),
        ("ret", opt(&f.ret, type_v)),
        ("body", list(&f.body, stmt_v)),
    ];
    parts.extend(decorators_v(&f.decorators));
    V::Node("FuncDef", parts)
}

/// Only if there are any: the prototype does not know them.
fn decorators_v(all: &[Decorator]) -> Option<(&'static str, V)> {
    let one = |d: &Decorator| {
        V::Node(
            "Decorator",
            vec![("name", s(&d.name)), ("args", list(&d.args, arg_v))],
        )
    };
    (!all.is_empty()).then(|| ("decorators", list(all, one)))
}

fn param_v(p: &Param) -> V {
    V::Node(
        "Param",
        vec![("name", s(&p.name)), ("type", opt(&p.ty, type_v))],
    )
}

fn struct_v(st: &StructDef) -> V {
    let mut parts = vec![
        ("name", s(&st.name)),
        ("fields", list(&st.fields, field_v)),
        ("methods", list(&st.methods, func_v)),
        ("is_model", boolean(st.is_model)),
    ];
    parts.extend(decorators_v(&st.decorators));
    V::Node("StructDef", parts)
}

fn field_v(f: &Field) -> V {
    V::Node(
        "Field",
        vec![
            ("name", s(&f.name)),
            ("type", type_v(&f.ty)),
            ("default", opt(&f.default, expr_v)),
        ],
    )
}

fn enum_v(e: &EnumDef) -> V {
    V::Node(
        "EnumDef",
        vec![
            ("name", s(&e.name)),
            ("variants", list(&e.variants, variant_v)),
        ],
    )
}

fn variant_v(v: &Variant) -> V {
    V::Node(
        "Variant",
        vec![("name", s(&v.name)), ("payload", list(&v.payload, type_v))],
    )
}

fn const_v(c: &ConstDef) -> V {
    V::Node(
        "ConstDef",
        vec![
            ("name", s(&c.name)),
            ("type", type_v(&c.ty)),
            ("value", expr_v(&c.value)),
        ],
    )
}

fn stmt_v(st: &Stmt) -> V {
    match &st.kind {
        StmtKind::Expr(e) => V::Node("ExprStmt", vec![("expr", expr_v(e))]),
        StmtKind::Assign {
            target,
            annotation,
            value,
        } => V::Node(
            "Assign",
            vec![
                ("target", expr_v(target)),
                ("annotation", opt(annotation, type_v)),
                ("value", expr_v(value)),
            ],
        ),
        StmtKind::AugAssign { op, target, value } => V::Node(
            "AugAssign",
            vec![
                ("op", s(op.symbol())),
                ("target", expr_v(target)),
                ("value", expr_v(value)),
            ],
        ),
        StmtKind::Pass => V::Node("Pass", vec![]),
        StmtKind::Break => V::Node("Break", vec![]),
        StmtKind::Continue => V::Node("Continue", vec![]),
        StmtKind::Return(value) => V::Node("Return", vec![("value", opt(value, expr_v))]),
        StmtKind::If { cond, body, orelse } => V::Node(
            "If",
            vec![
                ("cond", expr_v(cond)),
                ("body", list(body, stmt_v)),
                ("orelse", list(orelse, stmt_v)),
            ],
        ),
        StmtKind::While { cond, body } => V::Node(
            "While",
            vec![("cond", expr_v(cond)), ("body", list(body, stmt_v))],
        ),
        StmtKind::For {
            var,
            iterable,
            body,
            parallel,
            ..
        } => V::Node(
            "For",
            vec![
                ("var", s(var)),
                ("iterable", expr_v(iterable)),
                ("body", list(body, stmt_v)),
                ("parallel", boolean(*parallel)),
            ],
        ),
        StmtKind::Match { subject, cases } => V::Node(
            "Match",
            vec![("subject", expr_v(subject)), ("cases", list(cases, case_v))],
        ),
        StmtKind::Comptime(body) => V::Node("Comptime", vec![("body", list(body, stmt_v))]),
        StmtKind::With { context, var, body } => V::Node(
            "With",
            vec![
                ("context", expr_v(context)),
                ("var", opt(var, |v| s(&v.0))),
                ("body", list(body, stmt_v)),
            ],
        ),
        StmtKind::Try { body, var, handler } => V::Node(
            "Try",
            vec![
                ("body", list(body, stmt_v)),
                ("var", opt(var, |v| s(&v.0))),
                ("handler", list(handler, stmt_v)),
            ],
        ),
    }
}

fn case_v(c: &Case) -> V {
    V::Node(
        "Case",
        vec![
            ("pattern", pattern_v(&c.pattern)),
            ("body", list(&c.body, stmt_v)),
        ],
    )
}

fn pattern_v(p: &Pattern) -> V {
    match &p.kind {
        PatternKind::Wildcard => V::Node("WildcardPat", vec![]),
        PatternKind::Literal(e) => V::Node("LiteralPat", vec![("value", expr_v(e))]),
        PatternKind::Name(n) => V::Node("NamePat", vec![("name", s(n))]),
        PatternKind::Variant {
            enum_name,
            variant,
            bindings,
        } => V::Node(
            "VariantPat",
            vec![
                ("enum", opt_s(enum_name)),
                ("variant", s(variant)),
                ("bindings", list(bindings, opt_s)),
            ],
        ),
    }
}

fn arg_v(a: &Arg) -> V {
    V::Node(
        "Arg",
        vec![("name", opt_s(&a.name)), ("value", expr_v(&a.value))],
    )
}

fn expr_v(e: &Expr) -> V {
    match &e.kind {
        ExprKind::Int { value, suffix } => V::Node(
            "IntLit",
            vec![
                ("value", V::Scalar(value.to_string())),
                ("suffix", s(suffix)),
            ],
        ),
        ExprKind::Float { value, suffix } => V::Node(
            "FloatLit",
            vec![
                ("value", V::Scalar(repr_float(*value))),
                ("suffix", s(suffix)),
            ],
        ),
        ExprKind::Str(text) => V::Node("StrLit", vec![("value", s(text))]),
        ExprKind::Bool(b) => V::Node("BoolLit", vec![("value", boolean(*b))]),
        ExprKind::None => V::Node("NoneLit", vec![]),
        ExprKind::Name(id) => V::Node("Name", vec![("id", s(id))]),
        ExprKind::List(items) => V::Node("ListLit", vec![("items", list(items, expr_v))]),
        ExprKind::Unary { op, operand } => V::Node(
            "Unary",
            vec![("op", s(op.symbol())), ("operand", expr_v(operand))],
        ),
        ExprKind::Binary { op, left, right } => V::Node(
            "Binary",
            vec![
                ("op", s(op.symbol())),
                ("left", expr_v(left)),
                ("right", expr_v(right)),
            ],
        ),
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => V::Node(
            "Ternary",
            vec![
                ("cond", expr_v(cond)),
                ("then", expr_v(then)),
                ("otherwise", expr_v(otherwise)),
            ],
        ),
        ExprKind::Call { func, args } => V::Node(
            "Call",
            vec![("func", expr_v(func)), ("args", list(args, arg_v))],
        ),
        ExprKind::Tuple(items) => V::Node("Tuple", vec![("items", list(items, expr_v))]),
        ExprKind::Slice(parts) => {
            V::Node("Slice", vec![("parts", list(parts, |p| opt(p, expr_v)))])
        }
        ExprKind::Index { obj, index } => V::Node(
            "Index",
            vec![("obj", expr_v(obj)), ("index", expr_v(index))],
        ),
        ExprKind::Attribute { obj, name, .. } => {
            V::Node("Attribute", vec![("obj", expr_v(obj)), ("name", s(name))])
        }
    }
}
