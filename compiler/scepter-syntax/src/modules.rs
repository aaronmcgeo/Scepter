//! Modules (DQ-36): load every file a program imports and merge them into one `Module`.
//! A port of `prototype/scepter_proto/modules.py`.
//!
//! A file is a module. `import geometry.shapes` loads `geometry/shapes.scep` next to the main file;
//! `std.*` comes from the standard library. Every top-level name of an imported module is renamed
//! to its qualified form (`geometry.shapes.area`) and every reference to it is rewritten, so the
//! checker and the rest of the compiler see one ordinary program whose names contain dots.
//!
//! Spans: each file is lexed on its own, then its offsets are shifted by a base, so one number line
//! covers every file; `SourceMap::for_span` finds the file of any span for error messages.

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Expr, ExprKind, FuncDef, Item, Module, Pattern, PatternKind, Stmt, StmtKind, TypeArg, TypeRef,
};
use crate::diagnostics::{CompileError, Diagnostic, render};
use crate::lexer::{lex, lex_tolerant};
use crate::parser::{assigned, parse_from, parse_tolerant};
use crate::source::{Source, Span};

/// The files of a program, each at its own base offset. The main file is first, at base 0.
#[derive(Debug, Default)]
pub struct SourceMap {
    pub files: Vec<(usize, Source)>,
}

impl SourceMap {
    pub fn new(main: Source) -> Self {
        SourceMap {
            files: vec![(0, main)],
        }
    }

    pub fn main(&self) -> &Source {
        &self.files[0].1
    }

    fn add(&mut self, source: Source) -> usize {
        let base = self.files.last().map_or(0, |(b, s)| b + s.len() + 1);
        self.files.push((base, source));
        base
    }

    /// The file a span belongs to.
    pub fn for_span(&self, span: Span) -> &Source {
        let mut found = &self.files[0].1;
        for (base, source) in &self.files {
            if *base <= span.start {
                found = source;
            }
        }
        found
    }

    /// The source text a span covers, in whichever file it is.
    pub fn slice(&self, span: Span) -> String {
        let (base, source) = self
            .files
            .iter()
            .rev()
            .find(|(b, _)| *b <= span.start)
            .unwrap_or(&self.files[0]);
        source.slice(Span {
            start: span.start - base,
            end: span.end.saturating_sub(*base),
            ..span
        })
    }

    /// Like `render_all`, for diagnostics that may come from any file.
    pub fn render_all(&self, diags: &[Diagnostic]) -> String {
        let mut out = String::new();
        for d in diags {
            out.push_str(&render(d, self.for_span(d.span)));
            out.push_str("\n\n");
        }
        if diags.len() > 1 {
            out.push_str(&format!(
                "error: could not run `{}` because of {} errors\n",
                self.main().name,
                diags.len()
            ));
        }
        out
    }
}

fn shift(span: Span, base: usize) -> Span {
    Span {
        start: span.start + base,
        end: span.end + base,
        ..span
    }
}

fn one(d: Diagnostic) -> CompileError {
    CompileError {
        diagnostics: vec![d],
    }
}

/// What to do with an error: None stops at the first one (the compiler), Some collects them and goes
/// on (an editor).
type Sink = Option<Vec<Diagnostic>>;

fn report(sink: &mut Sink, d: Diagnostic) -> Result<(), CompileError> {
    match sink {
        Some(all) => {
            all.push(d);
            Ok(())
        }
        None => Err(one(d)),
    }
}

/// Lex and parse one file, with every span moved by `base` and expression ids from `first_id`.
fn parse_file(
    source: &Source,
    base: usize,
    first_id: u32,
    sink: &mut Sink,
) -> Result<Module, CompileError> {
    if let Some(all) = sink {
        let (mut tokens, errors) = lex_tolerant(source);
        all.extend(errors.into_iter().map(|d| Diagnostic {
            span: shift(d.span, base),
            ..d
        }));
        for t in &mut tokens {
            t.span = shift(t.span, base);
        }
        let (module, errors) = parse_tolerant(tokens, first_id);
        all.extend(errors);
        return Ok(module);
    }
    let mut tokens = lex(source).map_err(|e| CompileError {
        diagnostics: e
            .diagnostics
            .into_iter()
            .map(|d| Diagnostic {
                span: shift(d.span, base),
                ..d
            })
            .collect(),
    })?;
    for t in &mut tokens {
        t.span = shift(t.span, base);
    }
    parse_from(tokens, first_id)
}

/// How the loader finds a module's file: given the dotted path, return (the name shown in
/// messages, the text), or Err(the name shown in the "not found" message).
pub type Reader<'a> = dyn Fn(&[String]) -> Result<(String, String), String> + 'a;

/// Modules built into the compiler: `std.*`, `orb` and `orb.*`.
pub fn is_library(path: &[String]) -> bool {
    path.first().is_some_and(|p| p == "std" || p == "orb")
}

/// The name shown for module `path` imported from a main file called `main_name`.
pub fn shown_name(path: &[String], main_name: &str) -> String {
    let rel = format!("{}.scep", path.join("/"));
    if is_library(path) {
        return rel;
    }
    match main_name.rsplit_once('/') {
        Some((dir, _)) if !dir.is_empty() && dir != "." => format!("{dir}/{rel}"),
        _ => rel,
    }
}

/// Does the name end in `.sct`, the extension of v0.4, which v0.6 does not know any more (DQ-67)?
pub fn is_old_name(name: &str) -> bool {
    let extension = std::path::Path::new(name).extension();
    extension.is_some_and(|e| e.eq_ignore_ascii_case("sct"))
}

/// The error for a file with such a name.
pub fn old_extension(name: &str) -> Option<Diagnostic> {
    is_old_name(name).then(|| Diagnostic {
        code: "E0309",
        title: "Scepter files end in `.scep`, not in `.sct`".to_string(),
        span: Span {
            line: 1,
            col: 1,
            ..Span::default()
        },
        label: String::new(),
        help: "`scepter migrate` renames all `.sct` files of a folder; `scepter migrate --dry-run` only says which"
            .to_string(),
    })
}

/// The same as text. It is about the name, so no line of the file is shown.
pub fn old_extension_error(name: &str) -> Option<String> {
    let d = old_extension(name)?;
    Some(format!(
        "error[{}]: {}\n --> {name}\n  = help: {}\n",
        d.code, d.title, d.help
    ))
}

/// What the message about a module without a file says instead of its name: maybe there is one with the old extension.
pub fn missing(shown: String, there: impl Fn(&str) -> bool) -> String {
    match shown
        .strip_suffix(".scep")
        .map(|stem| format!("{stem}.sct"))
    {
        Some(old) if there(&old) => {
            format!("{shown}, only the old {old}: `scepter migrate` renames it")
        }
        _ => shown,
    }
}

fn defined_names(module: &Module) -> HashSet<String> {
    module
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Func(f) => Some(f.name.clone()),
            Item::Struct(s) => Some(s.name.clone()),
            Item::Enum(e) => Some(e.name.clone()),
            Item::Const(c) => Some(c.name.clone()),
            Item::Import { .. } => None,
        })
        .collect()
}

/// `from orb import nn` names a module of the library, not a member: it becomes an import of `orb.nn`
/// without names, which the qualifier reads as "call it `nn` here".
fn split_library_imports(module: &mut Module, read: &Reader<'_>) {
    let mut items = Vec::new();
    for item in std::mem::take(&mut module.items) {
        let Item::Import {
            span,
            path,
            names: Some(names),
        } = item
        else {
            items.push(item);
            continue;
        };
        let inner = |n: &String| [path.clone(), vec![n.clone()]].concat();
        let (modules, members): (Vec<_>, Vec<_>) = names
            .into_iter()
            .partition(|n| is_library(&path) && read(&inner(n)).is_ok());
        items.extend(modules.iter().map(|n| Item::Import {
            span,
            path: inner(n),
            names: Some(vec![]),
        }));
        if !members.is_empty() {
            items.push(Item::Import {
                span,
                path,
                names: Some(members),
            });
        }
    }
    module.items = items;
}

/// Parse the main file and everything it imports, and merge them into one Module.
pub fn load_program(smap: &mut SourceMap, read: &Reader<'_>) -> Result<Module, CompileError> {
    load(smap, read, &mut None)
}

/// For editors: the same, from a program that may be broken. What cannot be understood is left out.
pub fn load_tolerant(smap: &mut SourceMap, read: &Reader<'_>) -> (Module, Vec<Diagnostic>) {
    let mut sink = Some(Vec::new());
    let module = load(smap, read, &mut sink).unwrap_or_else(|_| Module {
        span: Span::default(),
        items: Vec::new(),
        expr_count: 0,
    });
    (module, sink.unwrap_or_default())
}

fn load(smap: &mut SourceMap, read: &Reader<'_>, sink: &mut Sink) -> Result<Module, CompileError> {
    let main_source = smap.main();
    let mut main_module = parse_file(main_source, 0, 0, sink)?;
    if !main_module
        .items
        .iter()
        .any(|i| matches!(i, Item::Import { .. }))
    {
        return Ok(main_module); // the common case: one file
    }
    split_library_imports(&mut main_module, read);
    let mut next_id = main_module.expr_count;
    let mut loaded: HashMap<String, Module> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut stack: Vec<(Module, Vec<String>, usize)> = Vec::new();
    // Depth-first loading (iterative): (module, chain of names that led here, next item to visit).
    let main_span = main_module.span;
    stack.push((main_module, vec![String::new()], 0));
    let mut main_done: Option<Module> = None;
    while let Some((module, chain, i)) = stack.pop() {
        let next_import =
            module
                .items
                .iter()
                .enumerate()
                .skip(i)
                .find_map(|(k, item)| match item {
                    Item::Import { span, path, .. } => Some((k, *span, path.clone())),
                    _ => None,
                });
        let Some((k, span, path)) = next_import else {
            // every import of this module is loaded
            let name = chain.last().cloned().unwrap_or_default();
            if name.is_empty() {
                main_done = Some(module);
            } else {
                loaded.insert(name.clone(), module);
                order.push(name);
            }
            continue;
        };
        let name = path.join(".");
        if let Some(pos) = chain.iter().position(|c| *c == name) {
            let mut cycle: Vec<String> = chain[pos..].to_vec();
            cycle.push(name);
            let d = Diagnostic::new(
                "E0307",
                "import cycle",
                span,
                cycle.join(" -> "),
                "move shared code into a third module",
            );
            report(sink, d)?;
            stack.push((module, chain, k + 1));
            continue;
        }
        let already =
            loaded.contains_key(&name) || stack.iter().any(|(_, c, _)| c.last() == Some(&name));
        stack.push((module, chain.clone(), k + 1));
        if already {
            continue;
        }
        let (shown, text) = match read(&path) {
            Ok(found) => found,
            Err(shown) => {
                let d = Diagnostic::new(
                    "E0306",
                    format!("module `{name}` not found"),
                    span,
                    format!("there is no file {shown}"),
                    "",
                );
                report(sink, d)?;
                continue;
            }
        };
        let source = Source::new(&shown, &text.replace("\r\n", "\n"));
        let base = smap.add(source);
        let mut sub = parse_file(
            &smap.files.last().expect("just added").1,
            base,
            next_id,
            sink,
        )?;
        // Importing a module does not run anything.
        let top = |i: &Item| matches!(i, Item::Func(f) if f.top_level);
        if let Some(i) = sub.items.iter().position(top) {
            let d = Diagnostic::new(
                "E0208",
                "statement not allowed at the top level",
                sub.items[i].span(),
                format!(
                    "`{name}` is imported, and only the program itself can have statements here"
                ),
                "put it into a function",
            );
            sub.items.remove(i);
            report(sink, d)?;
        }
        split_library_imports(&mut sub, read);
        next_id = sub.expr_count;
        let mut sub_chain = chain;
        sub_chain.push(name);
        stack.push((sub, sub_chain, 0));
    }

    let main_module = main_done.unwrap_or(Module {
        span: main_span,
        items: Vec::new(),
        expr_count: next_id,
    });
    // Each module's own names, taken before any renaming.
    let mut exports: HashMap<String, HashSet<String>> = loaded
        .iter()
        .map(|(n, m)| (n.clone(), defined_names(m)))
        .collect();
    exports.insert(String::new(), defined_names(&main_module));
    let mut items = Vec::new();
    for name in &order {
        let module = loaded.remove(name).expect("loaded");
        items.extend(Qualifier::new(&module, name, &exports, sink).run(module)?);
    }
    items.extend(Qualifier::new(&main_module, "", &exports, sink).run(main_module)?);
    Ok(Module {
        span: main_span,
        items,
        expr_count: next_id,
    })
}

/// The variables that the statements at the top level make, without those of inner blocks.
fn variables_of(items: &[Item]) -> HashSet<String> {
    let body = items.iter().filter_map(|i| match i {
        Item::Func(f) if f.top_level => Some(&f.body),
        _ => None,
    });
    body.flatten()
        .filter_map(|s| match &s.kind {
            StmtKind::Assign { target, .. } => match &target.kind {
                ExprKind::Name(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

struct Qualifier<'a> {
    prefix: String,
    exports: &'a HashMap<String, HashSet<String>>,
    env: HashMap<String, String>,
    /// The imported modules: how this file writes them, and their full names.
    modules: HashMap<String, String>,
    imports: Vec<(Span, Vec<String>, Option<Vec<String>>)>,
    locals: HashSet<String>,
    /// The variables at the top level of the program, which functions can read: they hide imported names.
    tops: HashSet<String>,
    sink: &'a mut Sink,
}

impl<'a> Qualifier<'a> {
    fn new(
        module: &Module,
        name: &str,
        exports: &'a HashMap<String, HashSet<String>>,
        sink: &'a mut Sink,
    ) -> Self {
        let prefix = if name.is_empty() {
            String::new()
        } else {
            format!("{name}.")
        };
        let env = defined_names(module)
            .into_iter()
            .map(|d| (d.clone(), format!("{prefix}{d}")))
            .collect();
        let imports = module
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Import { span, path, names } => Some((*span, path.clone(), names.clone())),
                _ => None,
            })
            .collect();
        Qualifier {
            prefix,
            exports,
            env,
            // The library `orb` may call its primitives like everyone else.
            modules: (name == "orb")
                .then(|| (name.to_string(), name.to_string()))
                .into_iter()
                .collect(),
            imports,
            locals: HashSet::new(),
            tops: match name.is_empty() {
                true => variables_of(&module.items),
                false => HashSet::new(),
            },
            sink,
        }
    }

    fn run(mut self, module: Module) -> Result<Vec<Item>, CompileError> {
        for (span, path, names) in std::mem::take(&mut self.imports) {
            let target = path.join(".");
            match names {
                None => {
                    self.modules.insert(target.clone(), target);
                }
                Some(names) if names.is_empty() => {
                    let short = path.last().cloned().unwrap_or_default();
                    self.modules.insert(short, target);
                }
                Some(names) => {
                    for n in names {
                        // A module that is not there has been reported already.
                        let known = self.exports.get(&target).is_none_or(|e| e.contains(&n));
                        if target != "orb" && !known {
                            let d = Diagnostic::new(
                                "E0308",
                                format!("`{n}` is not defined in module `{target}`"),
                                span,
                                "not found",
                                "",
                            );
                            report(self.sink, d)?;
                        }
                        self.env.insert(n.clone(), format!("{target}.{n}"));
                    }
                }
            }
        }
        let mut items = Vec::new();
        for mut item in module.items {
            match &mut item {
                Item::Import { .. } => continue,
                Item::Func(f) => {
                    self.function(f)?;
                    f.name = format!("{}{}", self.prefix, f.name);
                }
                Item::Struct(s) => {
                    for field in &mut s.fields {
                        self.locals.clear();
                        self.type_ref(&mut field.ty)?;
                        if let Some(d) = &mut field.default {
                            self.expr(d)?;
                        }
                    }
                    for m in &mut s.methods {
                        self.function(m)?;
                    }
                    s.name = format!("{}{}", self.prefix, s.name);
                }
                Item::Enum(e) => {
                    for v in &mut e.variants {
                        for t in &mut v.payload {
                            self.type_ref(t)?;
                        }
                    }
                    e.name = format!("{}{}", self.prefix, e.name);
                }
                Item::Const(c) => {
                    self.locals.clear();
                    self.type_ref(&mut c.ty)?;
                    self.expr(&mut c.value)?;
                    c.name = format!("{}{}", self.prefix, c.name);
                }
            }
            items.push(item);
        }
        Ok(items)
    }

    fn function(&mut self, f: &mut FuncDef) -> Result<(), CompileError> {
        self.locals = f.params.iter().map(|p| p.name.clone()).collect();
        assigned(&f.body, &mut self.locals);
        self.locals.extend(self.tops.iter().cloned());
        for p in &mut f.params {
            if let Some(t) = &mut p.ty {
                self.type_ref(t)?;
            }
        }
        if let Some(t) = &mut f.ret {
            self.type_ref(t)?;
        }
        self.stmts(&mut f.body)
    }

    fn check_member(&mut self, module: &str, member: &str, span: Span) -> Result<(), CompileError> {
        // The tensor primitives are part of the compiler (scepter-sema, shapes.rs), which reports
        // a name that is neither.
        if module == "orb" || self.exports.get(module).is_some_and(|e| e.contains(member)) {
            return Ok(());
        }
        let d = Diagnostic::new(
            "E0308",
            format!("`{member}` is not defined in module `{module}`"),
            span,
            "not found",
            "",
        );
        report(self.sink, d)
    }

    fn type_ref(&mut self, t: &mut TypeRef) -> Result<(), CompileError> {
        if let Some((module, member)) = t.name.rsplit_once('.') {
            if let Some(module) = self.modules.get(module).cloned() {
                self.check_member(&module, member, t.span)?;
                t.name = format!("{module}.{member}");
            }
        } else if let Some(q) = self.env.get(&t.name) {
            t.name = q.clone();
        }
        for a in &mut t.args {
            if let TypeArg::Type(inner) = a {
                self.type_ref(inner)?;
            }
        }
        Ok(())
    }

    fn stmts(&mut self, stmts: &mut [Stmt]) -> Result<(), CompileError> {
        for s in stmts {
            match &mut s.kind {
                StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e)?,
                StmtKind::Assign {
                    target,
                    annotation,
                    value,
                } => {
                    self.expr(target)?;
                    if let Some(a) = annotation {
                        self.type_ref(a)?;
                    }
                    self.expr(value)?;
                }
                StmtKind::AugAssign { target, value, .. } => {
                    self.expr(target)?;
                    self.expr(value)?;
                }
                StmtKind::If { cond, body, orelse } => {
                    self.expr(cond)?;
                    self.stmts(body)?;
                    self.stmts(orelse)?;
                }
                StmtKind::While { cond, body } => {
                    self.expr(cond)?;
                    self.stmts(body)?;
                }
                StmtKind::For { iterable, body, .. } => {
                    self.expr(iterable)?;
                    self.stmts(body)?;
                }
                StmtKind::Match { subject, cases } => {
                    self.expr(subject)?;
                    for c in cases {
                        self.pattern(&mut c.pattern)?;
                        self.stmts(&mut c.body)?;
                    }
                }
                StmtKind::Comptime(body) => self.stmts(body)?,
                StmtKind::With { context, body, .. } => {
                    self.expr(context)?;
                    self.stmts(body)?;
                }
                StmtKind::Try { body, handler, .. } => {
                    self.stmts(body)?;
                    self.stmts(handler)?;
                }
                StmtKind::Return(None) | StmtKind::Pass | StmtKind::Break | StmtKind::Continue => {}
            }
        }
        Ok(())
    }

    fn pattern(&mut self, p: &mut Pattern) -> Result<(), CompileError> {
        match &mut p.kind {
            PatternKind::Literal(e) => self.expr(e),
            PatternKind::Variant {
                enum_name: Some(n), ..
            } => {
                if let Some(q) = self.env.get(n.as_str()) {
                    *n = q.clone();
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// `a.b.c` as a string, if `e` is a chain of names whose first name is not a local variable.
    fn dotted(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Name(n) if !self.locals.contains(n) => Some(n.clone()),
            ExprKind::Attribute { obj, name, .. } => {
                self.dotted(obj).map(|o| format!("{o}.{name}"))
            }
            _ => None,
        }
    }

    fn expr(&mut self, e: &mut Expr) -> Result<(), CompileError> {
        match &mut e.kind {
            ExprKind::Name(n) => {
                if !self.locals.contains(n.as_str())
                    && let Some(q) = self.env.get(n.as_str())
                {
                    *n = q.clone();
                }
                Ok(())
            }
            ExprKind::Attribute {
                obj,
                name,
                name_span,
            } => {
                if let Some(chain) = self.dotted(obj)
                    && let Some(module) = self.modules.get(&chain).cloned()
                {
                    self.check_member(&module, name, *name_span)?;
                    e.kind = ExprKind::Name(format!("{module}.{name}"));
                    return Ok(());
                }
                self.expr(obj)
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                items.iter_mut().try_for_each(|i| self.expr(i))
            }
            ExprKind::Slice(parts) => parts.iter_mut().flatten().try_for_each(|i| self.expr(i)),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left)?;
                self.expr(right)
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.expr(cond)?;
                self.expr(then)?;
                self.expr(otherwise)
            }
            ExprKind::Call { func, args } => {
                self.expr(func)?;
                args.iter_mut().try_for_each(|a| self.expr(&mut a.value))
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj)?;
                self.expr(index)
            }
            ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::Str(_)
            | ExprKind::Bool(_)
            | ExprKind::None => Ok(()),
        }
    }
}
