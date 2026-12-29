//! What every name in a file means: where it is defined, where it is used, and its type.
//!
//! The checker decides what is right; this module follows the same scope rules (a block is a scope, the
//! first assignment declares, functions see all of the module) and writes down which name is which. The
//! types come from the checker's tables, so hover shows what the compiler thinks.

use std::collections::HashMap;

use scepter_sema::{CallKind, Checked, FuncSig, NameKind, Type};
use scepter_syntax::ast::{
    Arg, Expr, ExprKind, FuncDef, Item, Module, Pattern, PatternKind, Stmt, StmtKind, StructDef,
    TypeArg, TypeRef,
};
use scepter_syntax::source::Span;
use scepter_syntax::tokens::{Token, TokenKind as K};

/// The identity of a name. Two uses mean the same thing exactly when their symbols are equal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sym {
    /// A variable, parameter or dimension, by the offset where it is declared.
    Local(usize),
    /// A function, struct, enum or constant, by its full name (`geometry.area`).
    Item(String),
    /// A field, method or variant of a type.
    Member(String, String),
    /// A module, by its path (`orb.nn`).
    Module(String),
    /// Part of the language: `print`, `i64`, `Some`, `orb.exp`.
    Builtin(String),
    /// A method of a built-in type: the type's name and the method.
    Method(String, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Variable,
    Parameter,
    Dimension,
    Function,
    Struct,
    Enum,
    Const,
    Field,
    Method,
    Variant,
    Module,
}

#[derive(Clone, Debug)]
pub struct Def {
    /// The name where it is defined.
    pub span: Span,
    pub kind: Kind,
    /// How it is declared, as one line.
    pub text: String,
    pub ty: Option<Type>,
}

#[derive(Clone, Debug)]
pub struct Use {
    pub span: Span,
    pub sym: Sym,
    pub write: bool,
    /// The type here: the shape of a tensor variable can change from line to line.
    pub ty: Option<Type>,
}

/// Where a variable can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// From here to the end of the block.
    Here,
    /// In the block that follows: a parameter, a loop variable, a name in a pattern.
    Below,
    /// Not as a value: a size in the type of a field.
    Nowhere,
}

pub struct Local {
    pub name: String,
    pub sym: Sym,
    pub place: Place,
}

/// A place where the editor can show a type that is not written.
pub struct Hint {
    pub at: usize,
    pub ty: Type,
    /// Behind a `return`, not behind a new name.
    pub returned: bool,
}

#[derive(Default)]
pub struct Index {
    pub defs: HashMap<Sym, Def>,
    /// Every name in the root file, definitions included, in order.
    pub uses: Vec<Use>,
    /// Every expression in the root file with its type.
    pub exprs: Vec<(Span, Type)>,
    /// The variables of the root file, in the order in which they are declared.
    pub locals: Vec<Local>,
    /// What stands before a dot, by the offset of the name after it.
    pub receivers: Vec<(usize, Type)>,
    pub hints: Vec<Hint>,
}

impl Index {
    /// The name at an offset; right behind its last letter counts too.
    pub fn at(&self, offset: usize) -> Option<&Use> {
        let touching = |u: &&Use| u.span.start <= offset && offset <= u.span.end;
        // Where two names touch, the cursor belongs to the one that starts there.
        self.uses
            .iter()
            .filter(touching)
            .max_by_key(|u| u.span.start)
    }

    /// The smallest expression around an offset whose type is known.
    pub fn expr_at(&self, offset: usize) -> Option<&(Span, Type)> {
        let around = |e: &&(Span, Type)| e.0.start <= offset && offset < e.0.end;
        self.exprs
            .iter()
            .filter(around)
            .min_by_key(|e| e.0.end - e.0.start)
    }
}

/// Where the parts of a program are, for [`build`].
pub struct Program<'a> {
    pub module: &'a Module,
    pub checked: &'a Checked,
    /// The tokens of the root file (without NEWLINE, INDENT, DEDENT and EOF).
    pub tokens: &'a [Token],
    /// The imports of the root file, which the merged module no longer has.
    pub imports: &'a [Item],
    /// The offsets of the root file.
    pub root: (usize, usize),
    /// Every module of the program, with the start of its file.
    pub modules: &'a [(String, Span)],
}

pub fn build(p: &Program) -> Index {
    let mut b = Builder {
        p,
        index: Index::default(),
        scopes: vec![HashMap::new()],
        tops: HashMap::new(),
        in_header: false,
    };
    for (name, span) in p.modules {
        let text = format!("(module) {name}");
        b.define(Sym::Module(name.clone()), *span, Kind::Module, text, None);
    }
    p.module.items.iter().for_each(|i| b.define_item(i));
    p.imports.iter().for_each(|i| b.import(i));
    let here = |i: &&Item| (p.root.0..=p.root.1).contains(&i.span().start);
    // The variables of the program first: functions read them.
    let top = |i: &&Item| matches!(i, Item::Func(f) if f.top_level);
    p.module
        .items
        .iter()
        .filter(here)
        .filter(top)
        .for_each(|i| b.item(i));
    let rest = |i: &&Item| !top(i);
    p.module
        .items
        .iter()
        .filter(here)
        .filter(rest)
        .for_each(|i| b.item(i));
    let mut index = b.index;
    index.uses.sort_by_key(|u| (u.span.start, u.span.end));
    index
}

struct Builder<'a> {
    p: &'a Program<'a>,
    index: Index,
    scopes: Vec<HashMap<String, Sym>>,
    /// The variables at the top level.
    tops: HashMap<String, Sym>,
    /// Between `def` and the colon.
    in_header: bool,
}

/// The function's header, with the types that the checker found.
fn header(name: &str, f: &FuncDef, sig: Option<&FuncSig>) -> String {
    let mut types = sig.map_or(&[][..], |s| &s.params).iter();
    let mut params = Vec::new();
    for p in &f.params {
        let ty = p.ty.as_ref().and_then(|_| types.next());
        params.push(match ty {
            Some(t) => format!("{}: {t}", p.name),
            None => p.name.clone(),
        });
    }
    let ret = match sig.map(|s| &s.ret) {
        Some(t) if !t.is_none() => format!(" -> {t}"),
        _ => String::new(),
    };
    format!("def {name}({}){ret}", params.join(", "))
}

fn with_types(name: &str, types: &[Type]) -> String {
    if types.is_empty() {
        return name.to_string();
    }
    let types: Vec<String> = types.iter().map(ToString::to_string).collect();
    format!("{name}({})", types.join(", "))
}

impl Builder<'_> {
    // ---- definitions ----

    fn define(&mut self, sym: Sym, span: Span, kind: Kind, text: String, ty: Option<Type>) {
        let def = Def {
            span,
            kind,
            text,
            ty,
        };
        self.index.defs.entry(sym).or_insert(def); // of two definitions the first one counts
    }

    fn define_item(&mut self, item: &Item) {
        let checked = self.p.checked;
        match item {
            Item::Import { .. } => {}
            Item::Func(f) if f.top_level => {}
            Item::Func(f) => {
                let text = header(&f.name, f, checked.func(&f.name));
                let sym = Sym::Item(f.name.clone());
                self.define(sym, f.name_span, Kind::Function, text, None);
            }
            Item::Struct(s) => self.define_struct(s),
            Item::Enum(e) => {
                let ty = Type::Enum(e.name.clone());
                let text = format!("enum {}", e.name);
                let sym = Sym::Item(e.name.clone());
                self.define(sym, e.name_span, Kind::Enum, text, Some(ty.clone()));
                let info = checked.enum_info(&e.name);
                for v in &e.variants {
                    let payload = info.and_then(|i| i.variant(&v.name));
                    let types = payload.map_or(&[][..], |p| p.as_slice());
                    let text = format!("(variant) {}.{}", e.name, with_types(&v.name, types));
                    let sym = Sym::Member(e.name.clone(), v.name.clone());
                    self.define(sym, v.span, Kind::Variant, text, Some(ty.clone()));
                }
            }
            Item::Const(c) => {
                let ty = checked.const_type(&c.name).cloned();
                let shown = shown(ty.as_ref(), &c.ty.name);
                let text = match c.python_module() {
                    Some(module) => format!("(from Python) {}: py = {module}", c.name),
                    None => format!("(constant) {}: {shown}", c.name),
                };
                self.define(
                    Sym::Item(c.name.clone()),
                    c.name_span,
                    Kind::Const,
                    text,
                    ty,
                );
            }
        }
    }

    fn define_struct(&mut self, s: &StructDef) {
        let word = if s.is_model { "model" } else { "struct" };
        let ty = Some(Type::Struct(s.name.clone()));
        let text = format!("{word} {}", s.name);
        self.define(
            Sym::Item(s.name.clone()),
            s.name_span,
            Kind::Struct,
            text,
            ty,
        );
        let info = self.p.checked.struct_info(&s.name);
        for f in &s.fields {
            let ty = info.and_then(|i| i.field(&f.name)).cloned();
            let shown = shown(ty.as_ref(), &f.ty.name);
            let text = format!("(field) {}.{}: {shown}", s.name, f.name);
            let sym = Sym::Member(s.name.clone(), f.name.clone());
            self.define(sym, first(f.span, &f.name), Kind::Field, text, ty);
        }
        for m in &s.methods {
            let sig = info.and_then(|i| i.method(&m.name));
            let text = header(&format!("{}.{}", s.name, m.name), m, sig);
            let sym = Sym::Member(s.name.clone(), m.name.clone());
            self.define(sym, m.name_span, Kind::Method, text, None);
        }
    }

    // ---- tokens ----

    /// The number of the token that starts at an offset (or the next one).
    fn token(&self, start: usize) -> usize {
        self.p.tokens.partition_point(|t| t.span.start < start)
    }

    /// The name that starts at `start` and may be written `module.name`: what comes before the last dot,
    /// and the last part.
    fn dotted(&self, start: usize, end: usize) -> Option<(Option<Span>, Span)> {
        let tokens = self.p.tokens;
        let at = self.token(start);
        let mut last = at;
        if tokens.get(at)?.kind != K::NAME {
            return None;
        }
        while let (Some(dot), Some(name)) = (tokens.get(last + 1), tokens.get(last + 2)) {
            if dot.kind != K::DOT || name.kind != K::NAME || name.span.end > end {
                break;
            }
            last += 2;
        }
        let before = (last > at).then(|| tokens[at].span.join(tokens[last - 2].span));
        Some((before, tokens[last].span))
    }

    // ---- uses ----

    fn note(&mut self, span: Span, sym: Sym, write: bool, ty: Option<Type>) {
        let ty = ty.filter(|t| !t.is_error());
        self.index.uses.push(Use {
            span,
            sym,
            write,
            ty,
        });
    }

    fn lookup(&self, name: &str) -> Option<Sym> {
        self.scopes.iter().rev().find_map(|s| s.get(name).cloned())
    }

    fn declare(&mut self, name: &str, span: Span, kind: Kind, ty: Option<Type>) {
        let sym = Sym::Local(span.start);
        let what = match kind {
            Kind::Parameter => "parameter",
            Kind::Dimension => "dimension",
            _ => "variable",
        };
        let text = format!("({what}) {name}");
        self.define(sym.clone(), span, kind, text, ty.clone());
        self.note(span, sym.clone(), true, ty);
        let place = match kind {
            Kind::Dimension if !self.in_header => Place::Nowhere,
            Kind::Dimension | Kind::Parameter => Place::Below,
            _ => Place::Here,
        };
        self.index.locals.push(Local {
            name: name.to_string(),
            sym: sym.clone(),
            place,
        });
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), sym);
        }
    }

    /// A variable of the block that follows.
    fn declare_below(&mut self, name: &str, span: Span, ty: Option<Type>) {
        self.declare(name, span, Kind::Variable, ty);
        if let Some(local) = self.index.locals.last_mut() {
            local.place = Place::Below;
        }
    }

    /// A name that is not a local variable, as the module loader wrote it: `orb.nn.Linear`.
    fn global(&self, name: &str) -> Sym {
        let item = Sym::Item(name.to_string());
        if self.index.defs.contains_key(&item) {
            item
        } else {
            Sym::Builtin(name.to_string())
        }
    }

    /// The use of a global name, and of the module written before it.
    fn note_global(&mut self, name: &str, start: usize, end: usize, ty: Option<Type>) {
        let Some((before, last)) = self.dotted(start, end) else {
            return;
        };
        if let (Some(span), Some((module, _))) = (before, name.rsplit_once('.')) {
            self.note(span, Sym::Module(module.to_string()), false, None);
        }
        self.note(last, self.global(name), false, ty);
    }

    fn import(&mut self, item: &Item) {
        let Item::Import { span, path, names } = item else {
            return;
        };
        let tokens = self.p.tokens;
        let module = path.join(".");
        let at = self.token(span.start) + 1; // behind `import` or `from`
        let last = at + 2 * path.len() - 2;
        let (Some(a), Some(b)) = (tokens.get(at), tokens.get(last)) else {
            return;
        };
        let whole = a.span.join(b.span);
        self.note(whole, Sym::Module(module.clone()), false, None);
        for (k, name) in names.iter().flatten().enumerate() {
            // Behind the word `import` of `from a import b, c`.
            let Some(t) = tokens.get(last + 2 + 2 * k) else {
                break;
            };
            let full = format!("{module}.{name}");
            let as_module = Sym::Module(full.clone());
            let sym = if self.index.defs.contains_key(&as_module) {
                as_module
            } else {
                self.global(&full)
            };
            self.note(t.span, sym, false, None);
        }
    }

    // ---- walking the tree ----

    fn item(&mut self, item: &Item) {
        self.scopes = vec![HashMap::new()];
        match item {
            Item::Import { .. } => {}
            Item::Func(f) if f.top_level => {
                self.stmts(&f.body);
                self.tops = self.scopes.swap_remove(0);
            }
            Item::Func(f) => {
                let sig = self.p.checked.func(&f.name);
                self.function(f, Sym::Item(f.name.clone()), sig, None);
            }
            Item::Struct(s) => self.structure(s),
            Item::Enum(e) => {
                self.note(e.name_span, Sym::Item(e.name.clone()), true, None);
                for v in &e.variants {
                    let sym = Sym::Member(e.name.clone(), v.name.clone());
                    self.note(v.span, sym, true, None);
                    v.payload.iter().for_each(|t| self.type_ref(t));
                }
            }
            Item::Const(c) => {
                self.note(c.name_span, Sym::Item(c.name.clone()), true, None);
                self.type_ref(&c.ty);
                self.expr(&c.value);
            }
        }
    }

    fn structure(&mut self, s: &StructDef) {
        self.note(s.name_span, Sym::Item(s.name.clone()), true, None);
        for f in &s.fields {
            let sym = Sym::Member(s.name.clone(), f.name.clone());
            self.note(first(f.span, &f.name), sym, true, None);
            self.type_ref(&f.ty);
            f.default.iter().for_each(|d| self.expr(d));
        }
        let info = self.p.checked.struct_info(&s.name);
        for m in &s.methods {
            self.scopes = vec![HashMap::new()];
            let sym = Sym::Member(s.name.clone(), m.name.clone());
            let sig = info.and_then(|i| i.method(&m.name));
            self.function(m, sym, sig, Some(&s.name));
        }
    }

    fn function(&mut self, f: &FuncDef, sym: Sym, sig: Option<&FuncSig>, owner: Option<&str>) {
        self.note(f.name_span, sym, true, None);
        let mut types = sig.map_or(&[][..], |s| &s.params).iter();
        self.in_header = true;
        for p in &f.params {
            let ty = match (&p.ty, owner) {
                (None, Some(owner)) => Some(Type::Struct(owner.to_string())),
                _ => types.next().cloned(),
            };
            self.declare(&p.name, first(p.span, &p.name), Kind::Parameter, ty);
            p.ty.iter().for_each(|t| self.type_ref(t));
        }
        f.ret.iter().for_each(|t| self.type_ref(t));
        self.in_header = false;
        self.stmts(&f.body);
    }

    fn type_ref(&mut self, t: &TypeRef) {
        self.note_global(&t.name, t.span.start, t.span.end, None);
        for (i, a) in t.args.iter().enumerate() {
            match a {
                TypeArg::Type(d) if t.name == "Tensor" && i > 0 && d.args.is_empty() => {
                    self.dimension(&d.name, d.span);
                }
                TypeArg::Rest { span, name } if t.name == "Tensor" => {
                    let at = self.token(span.start) + 1; // behind the `*`
                    if let Some(token) = self.p.tokens.get(at) {
                        self.dimension(&format!("*{name}"), token.span);
                    }
                }
                TypeArg::Type(inner) => self.type_ref(inner),
                _ => {}
            }
        }
    }

    /// `B` in `Tensor[f32, B]`: the first one of a function (or struct) names the size.
    fn dimension(&mut self, name: &str, span: Span) {
        match self.lookup(name) {
            Some(sym) => self.note(span, sym, false, None),
            None => self.declare(name, span, Kind::Dimension, None),
        }
    }

    fn block(&mut self, stmts: &[Stmt]) {
        self.scopes.push(HashMap::new());
        self.stmts(stmts);
        self.scopes.pop();
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::Return(Some(e)) => {
                self.expr(e);
                self.hint(e.span.end, self.ty(e), true);
            }
            StmtKind::Assign {
                target,
                annotation,
                value,
            } => {
                self.expr(value);
                annotation.iter().for_each(|t| self.type_ref(t));
                let ExprKind::Name(name) = &target.kind else {
                    return self.expr(target);
                };
                let ty = self.ty(target);
                if annotation.is_none() && !self.is_plain(value) {
                    self.hint(target.span.end, ty.clone(), false);
                }
                match self.lookup(name) {
                    Some(sym) => self.note(target.span, sym, true, ty),
                    None => self.declare(name, target.span, Kind::Variable, ty),
                }
            }
            StmtKind::AugAssign { target, value, .. } => {
                self.expr(target);
                if let (ExprKind::Name(_), Some(u)) = (&target.kind, self.index.uses.last_mut()) {
                    u.write = true;
                }
                self.expr(value);
            }
            StmtKind::If { cond, body, orelse } => {
                self.expr(cond);
                self.block(body);
                self.block(orelse);
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::For {
                var,
                var_span,
                iterable,
                body,
                ..
            } => {
                self.expr(iterable);
                self.scopes.push(HashMap::new());
                let ty = self.bound(var_span.start, var);
                self.declare_below(var, *var_span, ty);
                self.stmts(body);
                self.scopes.pop();
            }
            StmtKind::Match { subject, cases } => {
                self.expr(subject);
                let subject = self.ty(subject);
                for c in cases {
                    self.scopes.push(HashMap::new());
                    self.pattern(&c.pattern, subject.as_ref());
                    self.stmts(&c.body);
                    self.scopes.pop();
                }
            }
            StmtKind::Comptime(body) => self.block(body),
            StmtKind::With { context, var, body } => {
                self.expr(context);
                self.scopes.push(HashMap::new());
                if let Some((name, span)) = var {
                    let ty = self.bound(span.start, name);
                    self.declare_below(name, *span, ty);
                }
                self.stmts(body);
                self.scopes.pop();
            }
            StmtKind::Try { body, var, handler } => {
                self.block(body);
                self.scopes.push(HashMap::new());
                if let Some((name, span)) = var {
                    let ty = self.bound(span.start, name);
                    self.declare_below(name, *span, ty);
                }
                self.stmts(handler);
                self.scopes.pop();
            }
            StmtKind::Return(None) | StmtKind::Pass | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn hint(&mut self, at: usize, ty: Option<Type>, returned: bool) {
        self.index
            .hints
            .extend(ty.map(|ty| Hint { at, ty, returned }));
    }

    /// Does the value itself show its type? Text, a bool, or a struct that is being built.
    fn is_plain(&self, value: &Expr) -> bool {
        let constructs = |k: &CallKind| matches!(k, CallKind::Construct(_));
        matches!(value.kind, ExprKind::Str(_) | ExprKind::Bool(_))
            || self.p.checked.calls.get(&value.id).is_some_and(constructs)
    }

    fn bound(&self, start: usize, name: &str) -> Option<Type> {
        let bound = &self.p.checked.bound;
        bound.get(&(start, name.to_string())).cloned()
    }

    fn pattern(&mut self, p: &Pattern, subject: Option<&Type>) {
        let variant = |name: &str| match subject {
            Some(Type::Enum(e)) => Sym::Member(e.clone(), name.to_string()),
            _ => Sym::Builtin(name.to_string()),
        };
        match &p.kind {
            PatternKind::Wildcard => {}
            PatternKind::Literal(e) => self.expr(e),
            PatternKind::Name(name) => {
                let variants = subject.and_then(|t| self.p.checked.variants_of(t));
                if variants.is_some_and(|v| v.iter().any(|(n, _)| n == name)) {
                    self.note(p.span, variant(name), false, subject.cloned());
                } else {
                    let ty = self.bound(p.span.start, name);
                    self.declare_below(name, p.span, ty);
                }
            }
            PatternKind::Variant {
                enum_name,
                variant: name,
                bindings,
            } => {
                let tokens = self.p.tokens;
                let mut at = self.token(p.span.start);
                if let (Some(e), Some(t)) = (enum_name, tokens.get(at)) {
                    self.note(t.span, self.global(e), false, None);
                    at += 2;
                }
                let Some(t) = tokens.get(at) else {
                    return;
                };
                self.note(t.span, variant(name), false, subject.cloned());
                for (k, name) in bindings.iter().enumerate() {
                    // Behind the variant and its bracket, with a comma after each.
                    let token = tokens.get(at + 2 + 2 * k);
                    if let (Some(name), Some(token)) = (name, token) {
                        let ty = self.bound(p.span.start, name);
                        self.declare_below(name, token.span, ty);
                    }
                }
            }
        }
    }

    fn ty(&self, e: &Expr) -> Option<Type> {
        let t = self.p.checked.types.get(e.id as usize);
        t.filter(|t| !t.is_error()).cloned()
    }

    fn expr(&mut self, e: &Expr) {
        let ty = self.ty(e);
        if let Some(t) = &ty {
            self.index.exprs.push((e.span, t.clone()));
        }
        match &e.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(sym) => self.note(e.span, sym, false, ty),
                None if self.p.checked.names.get(&e.id) == Some(&NameKind::Top) => {
                    if let Some(sym) = self.tops.get(name).cloned() {
                        self.note(e.span, sym, false, ty);
                    }
                }
                None => self.note_global(name, e.span.start, e.span.end, ty),
            },
            ExprKind::Attribute {
                obj,
                name,
                name_span,
            } => {
                if let ExprKind::Name(n) = &obj.kind
                    && self.lookup(n).is_none()
                    && self.p.checked.enum_info(n).is_some()
                {
                    self.note_global(n, obj.span.start, obj.span.end, None);
                    let sym = Sym::Member(n.clone(), name.clone());
                    return self.note(*name_span, sym, false, ty);
                }
                self.expr(obj);
                let receiver = self.ty(obj).map(|t| (name_span.start, t));
                self.index.receivers.extend(receiver);
                let sym = match self.ty(obj) {
                    Some(Type::Struct(s)) => Sym::Member(s, name.clone()),
                    Some(t) => Sym::Method(family(&t).to_string(), name.clone()),
                    None => return,
                };
                self.note(*name_span, sym, false, ty);
            }
            ExprKind::Call { func, args } => {
                self.expr(func);
                let constructs = match self.p.checked.calls.get(&e.id) {
                    Some(CallKind::Construct(name)) => Some(name.clone()),
                    _ => None,
                };
                args.iter().for_each(|a| self.arg(a, constructs.as_ref()));
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                items.iter().for_each(|i| self.expr(i));
            }
            ExprKind::Slice(parts) => parts.iter().flatten().for_each(|i| self.expr(i)),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.expr(then);
                self.expr(cond);
                self.expr(otherwise);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
            }
            ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::None => {}
        }
    }

    /// `x=1.0` when a struct is built names a field.
    fn arg(&mut self, a: &Arg, constructs: Option<&String>) {
        if let (Some(name), Some(owner)) = (&a.name, constructs) {
            let sym = Sym::Member(owner.clone(), name.clone());
            self.note(first(a.span, name), sym, false, None);
        }
        self.expr(&a.value);
    }
}

fn shown(ty: Option<&Type>, written: &str) -> String {
    ty.map_or(written.to_string(), ToString::to_string)
}

/// The name of a built-in type without its arguments.
pub fn family(t: &Type) -> &'static str {
    match t {
        Type::List(_) => "list",
        Type::Dict(..) => "dict",
        Type::Set(_) => "set",
        Type::Option(_) => "Option",
        Type::Result(..) => "Result",
        Type::Vec(..) => "vec",
        Type::Tensor { .. } => "Tensor",
        _ => "value",
    }
}

/// The span of `name` at the start of a longer one.
fn first(span: Span, name: &str) -> Span {
    Span {
        end: span.start + name.chars().count(),
        ..span
    }
}
