//! Completion and signature help.
//!
//! Both are asked for in the middle of a line that does not parse yet: `p.` or `f(1, `. When the program as
//! it stands has no answer, the question is put to a trial copy of it, in which the unfinished statement is
//! replaced by the part that matters: the value before the dot, or the function before the bracket.

use std::rc::Rc;

use lsp_types::{
    CompletionItem, CompletionItemKind, Documentation, MarkupContent, MarkupKind,
    ParameterInformation, ParameterLabel, SignatureHelp, SignatureInformation,
};
use scepter_sema::{StructInfo, Type};
use scepter_syntax::ast::{Item, Stmt, StmtKind};
use scepter_syntax::source::Source;
use scepter_syntax::stdlib;

use crate::analysis::{Analysis, Workspace, module_name};
use crate::builtins;
use crate::cursor::{Cursor, value_start};
use crate::edits::{matches, pattern, patterns};
use crate::features::describe;
use crate::index::{Kind, Place, Sym, Use, family};
use crate::text::library_name;

/// A name that nobody uses, for the place where one is missing.
const MISSING: &str = "__missing_name";

/// Keywords that start a statement in a block, and those inside an expression.
const STATEMENTS: [&str; 15] = [
    "if",
    "elif",
    "else",
    "for",
    "while",
    "match",
    "case",
    "with",
    "return",
    "break",
    "continue",
    "pass",
    "par for",
    "try",
    "except PyError as e",
];
const EXPRESSIONS: [&str; 10] = [
    "and", "or", "not", "in", "if", "else", "True", "False", "None", "Nothing",
];
const TOP_LEVEL: [&str; 6] = ["def", "struct", "model", "enum", "import", "from"];

fn markdown(text: String) -> Documentation {
    let kind = MarkupKind::Markdown;
    Documentation::MarkupContent(MarkupContent { kind, value: text })
}

/// `group` orders the list: what is closest to the cursor comes first.
fn item(
    label: &str,
    kind: CompletionItemKind,
    group: u8,
    about: (String, String),
) -> CompletionItem {
    let (detail, doc) = about;
    CompletionItem {
        label: label.to_string(),
        kind: Some(kind),
        detail: Some(detail).filter(|d| !d.is_empty()),
        documentation: Some(doc).filter(|d| !d.is_empty()).map(markdown),
        sort_text: Some(format!("{group}{label}")),
        ..Default::default()
    }
}

fn kind_of(kind: Kind) -> CompletionItemKind {
    match kind {
        Kind::Variable | Kind::Parameter => CompletionItemKind::VARIABLE,
        Kind::Dimension => CompletionItemKind::TYPE_PARAMETER,
        Kind::Function => CompletionItemKind::FUNCTION,
        Kind::Struct => CompletionItemKind::STRUCT,
        Kind::Enum => CompletionItemKind::ENUM,
        Kind::Const => CompletionItemKind::CONSTANT,
        Kind::Field => CompletionItemKind::FIELD,
        Kind::Method => CompletionItemKind::METHOD,
        Kind::Variant => CompletionItemKind::ENUM_MEMBER,
        Kind::Module => CompletionItemKind::MODULE,
    }
}

/// The entry for something that is defined in Scepter.
fn defined(a: &Analysis, label: &str, sym: &Sym, group: u8) -> Option<CompletionItem> {
    let def = a.index.defs.get(sym)?;
    let u = Use {
        span: def.span,
        sym: sym.clone(),
        write: false,
        ty: def.ty.clone(),
    };
    Some(item(label, kind_of(def.kind), group, describe(a, &u)?))
}

pub fn complete(ws: &Workspace, a: &Rc<Analysis>, offset: usize) -> Vec<CompletionItem> {
    let source = a.source();
    let c = Cursor::new(source, offset);
    let before: String = source.chars()[c.statement..c.word].iter().collect();
    let words: Vec<&str> = before.split_whitespace().collect();
    let starts_with_digit = source.chars()[c.word..c.offset]
        .first()
        .is_some_and(char::is_ascii_digit);
    if c.in_text || starts_with_digit {
        return Vec::new();
    }
    match words.as_slice() {
        ["from"] => {
            // A package has no file of its own, but modules can be imported from it.
            let std = item("std", CompletionItemKind::MODULE, 0, Default::default());
            let python = item("python", CompletionItemKind::MODULE, 1, Default::default());
            return modules(ws, a, "")
                .into_iter()
                .chain([std, python])
                .collect();
        }
        ["@"] => {
            let all = [
                (
                    "export",
                    "Shows it to Python: `scepter build --python-module NAME file.scep`.",
                ),
                (
                    "property_test",
                    "`scepter test file.scep` looks for values for which it is not true.",
                ),
                (
                    "generator",
                    "Makes the values of the type that it returns, for property tests.",
                ),
            ];
            let offer = |(name, what): (&str, &str)| {
                let about = (format!("@{name}"), what.to_string());
                item(name, CompletionItemKind::KEYWORD, 0, about)
            };
            return all.into_iter().map(offer).collect();
        }
        ["import", ..] => return modules(ws, a, words.get(1).unwrap_or(&"")),
        ["from", path] if c.dot.is_some() => return modules(ws, a, path),
        ["from", "python", "import", ..] => {
            // Which ones this Python has is not known here.
            let known = scepter_syntax::beginners::OF_PYTHON.iter();
            return known
                .map(|m| item(m, CompletionItemKind::MODULE, 0, Default::default()))
                .collect();
        }
        ["from", path, "import", ..] => return exports(ws, a, &c, path),
        ["case"] if c.dot.is_none() => return cases(a, &c),
        ["def" | "struct" | "model" | "enum" | "for"] | ["par", "for"] => return Vec::new(),
        _ => {}
    }
    match c.dot {
        Some(dot) => {
            let mut out = members(ws, a, &c, dot);
            out.extend(packages(a, dot));
            out
        }
        None => names(ws, a, &c, before.trim().is_empty()),
    }
}

// ---- names ----

fn names(ws: &Workspace, a: &Rc<Analysis>, c: &Cursor, starts: bool) -> Vec<CompletionItem> {
    let source = a.source();
    let line = source.span(c.offset, c.offset);
    let indent = source.line_chars(line.line).iter();
    let indent = indent.take_while(|c| **c == ' ').count().min(line.col - 1);
    let keyword = |k: &&'static str| item(k, CompletionItemKind::KEYWORD, 4, Default::default());
    let statement = (a.global(c.statement), a.global(c.word));
    // Beside a `main`, a statement at the top level would be an error.
    let has_main = |i: &Item| matches!(i, Item::Func(f) if f.name == "main" && !f.top_level);
    if starts && indent == 0 && a.outline.iter().any(has_main) {
        return TOP_LEVEL.iter().map(keyword).collect();
    }
    let mut out = locals(a, a.global(c.offset), statement, indent);

    // The fields of a struct that is being built.
    if let Some(open) = c.open.last().filter(|o| o.bracket == '(')
        && let Some((b, u)) = callee(ws, a, c, open.at)
        && let Sym::Item(name) = &u.sym
        && let Some(info) = b.checked.struct_info(name)
    {
        for (field, _) in &info.fields {
            let sym = Sym::Member(name.clone(), field.clone());
            let label = format!("{field}=");
            out.extend(defined(&b, &label, &sym, 0));
        }
    }

    let prefix = a.prefix();
    for sym in a.index.defs.keys() {
        if let Sym::Item(full) = sym
            && let Some(name) = full.strip_prefix(&prefix)
            && !name.contains('.')
        {
            out.extend(defined(a, name, sym, 2));
        }
    }
    for import in &a.outline {
        let Item::Import { path, names, .. } = import else {
            continue;
        };
        let module = path.join(".");
        let Some(names) = names else {
            out.extend(defined(a, &module, &Sym::Module(module.clone()), 2));
            continue;
        };
        for name in names {
            let full = format!("{module}.{name}");
            let found = defined(a, name, &Sym::Module(full.clone()), 2);
            out.extend(found.or_else(|| defined(a, name, &Sym::Item(full), 2)));
        }
    }
    for (name, is_type) in builtins::names() {
        let kind = if is_type {
            CompletionItemKind::CLASS
        } else {
            CompletionItemKind::FUNCTION
        };
        let about = builtins::describe(name).unwrap_or_default();
        out.push(item(name, kind, 3, about));
    }
    if starts {
        out.extend(STATEMENTS.iter().map(keyword));
        out.extend(["True", "False", "not"].iter().map(keyword));
        if indent == 0 {
            out.extend(TOP_LEVEL.iter().map(keyword));
        }
    } else {
        out.extend(EXPRESSIONS.iter().map(keyword));
    }
    out
}

/// The variables that can be used at an offset. `indent`: how far the line there is indented, which says
/// which of the blocks that end near it still counts. `statement`: where the statement there starts, and the
/// word at the cursor; what it declares itself cannot be used in it yet.
fn locals(
    a: &Analysis,
    offset: usize,
    statement: (usize, usize),
    indent: usize,
) -> Vec<CompletionItem> {
    let blocks = a.blocks();
    let file = a.global(0)..a.global(a.source().chars().len());
    let words = a.source().chars()[statement.0 - file.start..].iter();
    let words = words.skip_while(|c| **c == ' ');
    let is_with = words.take(5).collect::<String>() == "with ";
    let mut out: Vec<CompletionItem> = Vec::new();
    for local in a.index.locals.iter().rev() {
        let Sym::Local(at) = local.sym else {
            continue;
        };
        let block = match local.place {
            Place::Nowhere => None,
            Place::Here => {
                let around = blocks.iter().filter(|b| b.0 <= at && at < b.1);
                around.max_by_key(|b| b.0)
            }
            Place::Below => blocks.iter().find(|b| b.0 > at),
        };
        let visible = |b: &(usize, usize, usize)| b.0 <= offset && offset <= b.1 && b.2 <= indent;
        let known = match (local.place, block) {
            // At the top level: for what comes later, and for functions wherever they are.
            (Place::Here, None) => {
                file.contains(&at) && (at < statement.0 || blocks.iter().any(visible))
            }
            (Place::Here, Some(b)) => at < statement.0 && visible(b),
            // `with a as x, f(x) as y:`: the second one can use the first.
            (_, b) => b.is_some_and(visible) || is_with && statement.0 < at && at < statement.1,
        };
        let new = !local.name.starts_with('*') && !out.iter().any(|i| i.label == local.name);
        if known && new {
            out.extend(defined(a, &local.name, &local.sym, 1));
        }
    }
    out
}

/// The patterns that fit behind `case`.
fn cases(a: &Analysis, c: &Cursor) -> Vec<CompletionItem> {
    // The `match` this belongs to: the last one above that is indented less.
    let column = a.source().span(c.word, c.word).col - "case ".len();
    let own = |s: &&Stmt| s.span.start < a.global(c.offset) && s.span.col < column;
    let found = matches(a).into_iter().filter(own);
    let found = found.max_by_key(|s| s.span.start);
    let Some(StmtKind::Match { subject, .. }) = found.map(|s| &s.kind) else {
        return Vec::new();
    };
    let one = |(name, values): (String, usize)| CompletionItem {
        insert_text: Some(pattern(&name, values)),
        ..item(
            &name,
            CompletionItemKind::ENUM_MEMBER,
            0,
            (pattern(&name, values), String::new()),
        )
    };
    let mut out: Vec<CompletionItem> = patterns(a, subject.span.start)
        .into_iter()
        .map(one)
        .collect();
    let ty = a.index.exprs.iter();
    let ty = ty.filter(|e| e.0.start == subject.span.start).map(|e| &e.1);
    for t in ty {
        if let Type::Enum(name) = t {
            let short = name.strip_prefix(&a.prefix()).unwrap_or(name);
            out.extend(defined(a, short, &Sym::Item(name.clone()), 1)); // `case Shape.Circle(r)`
        }
    }
    let rest = "Everything that no case above matches.".to_string();
    out.push(item(
        "_",
        CompletionItemKind::KEYWORD,
        1,
        (String::new(), rest),
    ));
    out
}

// ---- after a dot ----

/// What stands before a dot.
enum Receiver {
    Value(Type),
    Module(String),
    Enum(String),
}

/// What stands before the dot at `dot`, when the name behind it starts at `name` (both in the program).
fn receiver(a: &Analysis, dot: usize, name: usize) -> Option<Receiver> {
    let value = a.index.receivers.iter().find(|r| r.0 == name);
    if let Some((_, ty)) = value {
        return Some(Receiver::Value(ty.clone()));
    }
    let u = a.index.uses.iter().find(|u| u.span.end == dot)?;
    match &u.sym {
        Sym::Module(m) => Some(Receiver::Module(m.clone())),
        Sym::Item(e) if a.checked.enum_info(e).is_some() => Some(Receiver::Enum(e.clone())),
        _ => u.ty.clone().map(Receiver::Value),
    }
}

/// The program with some characters replaced, analysed again.
fn with(ws: &Workspace, a: &Analysis, from: usize, to: usize, new: &str) -> Option<Rc<Analysis>> {
    let chars = a.source().chars();
    let mut text: String = chars[..from].iter().collect();
    text.push_str(new);
    text.extend(&chars[to..]);
    let path = a.path().to_string();
    ws.trial([(path.clone(), text)]).analysis(&path)
}

/// The program with the statement at the cursor replaced by `value` alone. Returns where the value ends.
fn alone(ws: &Workspace, a: &Analysis, c: &Cursor, value: &str) -> Option<(Rc<Analysis>, usize)> {
    let source = a.source();
    let line = source.span(c.offset, c.offset).line;
    let end = source.line_start(line) + source.line_chars(line).len();
    let indent = |line: &[char]| line.iter().take_while(|c| **c == ' ').count();
    let own = indent(&source.chars()[c.statement..end]);
    // A statement with a block below it has to stay one, or the block would be an error.
    let mut below = (line + 1..=source.line_count()).map(|n| source.line_chars(n));
    let next = below.find(|l| l.iter().any(|c| *c != ' '));
    let opens = next.is_some_and(|l| indent(l) > own);
    let (head, tail) = if opens { ("if ", ":") } else { ("", "") };
    let new = format!("{}{head}{value}{tail}", " ".repeat(own));
    let b = with(ws, a, c.statement, end, &new)?;
    Some((b, c.statement + own + head.len() + value.chars().count()))
}

fn slice(source: &Source, from: usize, to: usize) -> String {
    source.chars()[from..to].iter().collect()
}

/// `std.` when the file has `import std.fs`: the next part of the names of imported modules.
fn packages(a: &Analysis, dot: usize) -> Vec<CompletionItem> {
    let source = a.source();
    let before = slice(source, value_start(source, dot), dot + 1);
    let mut parts: Vec<&str> = Vec::new();
    for import in &a.index.defs {
        if let (Sym::Module(module), true) = (import.0, imported_whole(a, import.0))
            && let Some(rest) = module.strip_prefix(&before)
        {
            let part = rest.split('.').next().unwrap_or(rest);
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
    }
    let module = |m: &&str| item(m, CompletionItemKind::MODULE, 0, Default::default());
    parts.iter().map(module).collect()
}

/// Is there a line `import module` (and not only `from ... import`) for it?
fn imported_whole(a: &Analysis, sym: &Sym) -> bool {
    a.outline.iter().any(|item| match (item, sym) {
        (Item::Import { path, names, .. }, Sym::Module(m)) => {
            names.is_none() && path.join(".") == *m
        }
        _ => false,
    })
}

fn members(ws: &Workspace, a: &Rc<Analysis>, c: &Cursor, dot: usize) -> Vec<CompletionItem> {
    let find = |b: &Rc<Analysis>, dot: usize| {
        let found = receiver(b, b.global(dot), b.global(dot + 1));
        found.map(|r| (b.clone(), r))
    };
    let typed = c.word < c.offset;
    let found = typed
        .then(|| find(a, dot))
        .flatten()
        .or_else(|| find(&with(ws, a, c.offset, c.offset, MISSING)?, dot))
        .or_else(|| {
            let start = value_start(a.source(), dot);
            let value = slice(a.source(), start, dot);
            let (b, end) = alone(ws, a, c, &format!("{value}.{MISSING}"))?;
            find(&b, end - MISSING.len() - 1)
        });
    let Some((b, receiver)) = found else {
        return Vec::new();
    };
    match receiver {
        Receiver::Module(module) => members_of_module(&b, &module),
        Receiver::Enum(name) => {
            let variants = b.checked.enum_info(&name).map(|e| e.variants.clone());
            let variants = variants.into_iter().flatten();
            let member = |v: String| Sym::Member(name.clone(), v);
            variants
                .filter_map(|(v, _)| defined(&b, &v, &member(v.clone()), 0))
                .collect()
        }
        Receiver::Value(Type::Struct(name)) => members_of_struct(&b, &name),
        Receiver::Value(ty) => {
            let family = family(&ty);
            let method = |name: &&str| {
                let about = builtins::describe_method(family, name).unwrap_or_default();
                item(name, CompletionItemKind::METHOD, 0, about)
            };
            builtins::methods(family).iter().map(method).collect()
        }
    }
}

fn members_of_struct(b: &Analysis, name: &str) -> Vec<CompletionItem> {
    let member = |n: &str| Sym::Member(name.to_string(), n.to_string());
    if let Some(info) = b.checked.struct_info(name) {
        let fields = info.fields.iter().map(|(n, _)| (n, 0));
        let methods = info.methods.iter().map(|m| (&m.name, 1));
        let all = fields.chain(methods);
        return all
            .filter_map(|(n, group)| defined(b, n, &member(n), group))
            .collect();
    }
    // The record that `value_and_grad` returns.
    let record = b.checked.records.iter().find(|(n, _)| n == name);
    let fields = record.into_iter().flat_map(|(_, fields)| fields);
    // With one gradient, `g0` is only another name for `grad`; with several it is the first of them.
    let several = fields.clone().any(|(n, _)| n == "g1");
    let fields = fields.filter(|(n, _)| several || n != "g0");
    fields
        .map(|(n, t)| {
            let about = (format!("(field) {n}: {t}"), String::new());
            item(n, CompletionItemKind::FIELD, 0, about)
        })
        .collect()
}

fn members_of_module(b: &Analysis, module: &str) -> Vec<CompletionItem> {
    let mut out = Vec::new();
    for sym in b.index.defs.keys() {
        let (Sym::Item(full) | Sym::Module(full)) = sym else {
            continue;
        };
        let inside = full.strip_prefix(module).and_then(|n| n.strip_prefix('.'));
        if let Some(name) = inside.filter(|n| !n.contains('.') && !n.starts_with('_')) {
            out.extend(defined(b, name, sym, 0));
        }
    }
    if module == "orb" {
        for name in builtins::orb_names() {
            let about = builtins::describe(&format!("orb.{name}")).unwrap_or_default();
            out.push(item(name, CompletionItemKind::FUNCTION, 1, about));
        }
    }
    out
}

// ---- imports ----

/// The modules that can be imported here: those of the library, and the files next to this one and below.
fn modules(ws: &Workspace, a: &Analysis, typed: &str) -> Vec<CompletionItem> {
    let mut found: Vec<String> = stdlib::FILES.iter().map(|(n, _)| module_name(n)).collect();
    if let Some((dir, _)) = a.path().rsplit_once('/') {
        for path in ws.files().iter().filter(|p| *p != a.path()) {
            let inside = path.strip_prefix(dir).and_then(|p| p.strip_prefix('/'));
            let importable = |p: &&str| library_name(path).is_none() && !p.contains(' ');
            found.extend(inside.filter(importable).map(module_name));
        }
    }
    // Behind `import orb.` only the part that is missing.
    let done = typed.rfind('.').map_or("", |dot| &typed[..=dot]);
    let rest = found.iter().filter_map(|m| m.strip_prefix(done));
    rest.map(|m| item(m, CompletionItemKind::MODULE, 0, Default::default()))
        .collect()
}

/// What `from module import` can name.
fn exports(ws: &Workspace, a: &Rc<Analysis>, c: &Cursor, module: &str) -> Vec<CompletionItem> {
    let mut out = Vec::new();
    if let Some((b, _)) = alone(ws, a, c, &format!("import {module}")) {
        out = members_of_module(&b, module);
    }
    // `from orb import nn` names a module of the library; `from orb import io.gguf` is not possible.
    let library = stdlib::FILES.iter().map(|(n, _)| module_name(n));
    for name in library {
        let inside = name.strip_prefix(module).and_then(|n| n.strip_prefix('.'));
        if let Some(inside) = inside.filter(|n| !n.contains('.')) {
            out.push(item(
                inside,
                CompletionItemKind::MODULE,
                0,
                Default::default(),
            ));
        }
    }
    out
}

// ---- signature help ----

/// The function whose arguments start at the bracket at `open`.
fn callee(
    ws: &Workspace,
    a: &Rc<Analysis>,
    c: &Cursor,
    open: usize,
) -> Option<(Rc<Analysis>, Use)> {
    let at = |b: &Rc<Analysis>, end: usize| {
        let mut uses = b.index.uses.iter();
        let found = uses.find(|u| u.span.end == b.global(end) && !u.write);
        found.map(|u| (b.clone(), u.clone()))
    };
    let start = value_start(a.source(), open);
    let value = slice(a.source(), start, open);
    let is_header = slice(a.source(), c.statement, start).trim() == "def";
    if value.is_empty() || is_header {
        return None;
    }
    at(a, open).or_else(|| {
        let (b, end) = alone(ws, a, c, &value)?;
        at(&b, end)
    })
}

pub fn signature_help(ws: &Workspace, a: &Rc<Analysis>, offset: usize) -> Option<SignatureHelp> {
    let c = Cursor::new(a.source(), offset);
    let open = c.open.iter().rev().find(|o| o.bracket == '(')?;
    if c.in_text && c.open.is_empty() {
        return None;
    }
    let (b, u) = callee(ws, a, &c, open.at)?;
    let (code, doc) = describe(&b, &u)?;
    let code = match &u.sym {
        Sym::Item(name) => b.checked.struct_info(name).map_or(code, building),
        _ => code,
    };
    // `f(x, name=`: the argument with that name, wherever it stands.
    let argument: String = a.source().chars()[open.at + 1..c.offset].iter().collect();
    let named = argument.rsplit(',').next().and_then(|a| a.split_once('='));
    let named = named.map(|(n, _)| n.trim().to_string());
    let signatures: Vec<SignatureInformation> = signatures(&code)
        .into_iter()
        .map(|(label, params)| {
            let by_name = named.as_ref().and_then(|n| {
                let text = |p: &(u32, u32)| &label[p.0 as usize..p.1 as usize];
                params
                    .iter()
                    .position(|p| text(p).split(':').next() == Some(n))
            });
            let active = by_name.unwrap_or(open.commas) as u32;
            let info = |p: &(u32, u32)| ParameterInformation {
                label: ParameterLabel::LabelOffsets([p.0, p.1]),
                documentation: None,
            };
            SignatureInformation {
                parameters: Some(params.iter().map(info).collect()),
                active_parameter: Some(active),
                documentation: Some(doc.clone()).filter(|d| !d.is_empty()).map(markdown),
                label,
            }
        })
        .collect();
    // Of several forms, the first one with room for another argument.
    let room = |s: &SignatureInformation| {
        let params = s.parameters.as_ref().map_or(0, Vec::len);
        params > open.commas
    };
    let best = signatures.iter().position(room).unwrap_or(0) as u32;
    let active = signatures.get(best as usize)?.active_parameter;
    Some(SignatureHelp {
        signatures,
        active_signature: Some(best),
        active_parameter: active,
    })
}

/// A struct as the function that builds it.
fn building(info: &StructInfo) -> String {
    let field = |(name, ty): &(String, Type)| {
        let default = if info.defaults.contains(name) {
            " = ..."
        } else {
            ""
        };
        format!("{name}: {ty}{default}")
    };
    let fields: Vec<String> = info.fields.iter().map(field).collect();
    format!("{}({})", info.name, fields.join(", "))
}

/// Split at the commas that are outside of brackets: the start and end of each part, in bytes.
fn parts(text: &str) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push((start, text.len()));
    let trim = |(a, b): (usize, usize)| {
        let part = &text[a..b];
        let lead = part.len() - part.trim_start().len();
        (a + lead, a + lead + part.trim().len())
    };
    out.into_iter().map(trim).filter(|(a, b)| a < b).collect()
}

/// The forms of a call, each with the places of its parameters. `range(stop), range(start, stop)` are two.
fn signatures(code: &str) -> Vec<(String, Vec<(u32, u32)>)> {
    let code = code.strip_prefix("def ").unwrap_or(code);
    let code = code.strip_prefix("(variant) ").unwrap_or(code);
    let mut out = Vec::new();
    for (from, to) in parts(code) {
        let form = &code[from..to];
        let Some(open) = form.find('(') else {
            continue;
        };
        let mut depth = 0;
        let close = form[open..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == '(') - i32::from(*c == ')');
            depth == 0
        });
        let Some((len, _)) = close else {
            continue;
        };
        let inside = &form[open + 1..open + len];
        let params = parts(inside).into_iter();
        let params = params
            .map(|(a, b)| (a + open + 1, b + open + 1))
            .filter(|(a, b)| form[*a..*b] != *"self")
            .map(|(a, b)| (a as u32, b as u32));
        out.push((form.to_string(), params.collect()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_taken_apart() {
        let show = |code: &str| -> Vec<String> {
            let one = |(form, params): (String, Vec<(u32, u32)>)| {
                let text = |p: &(u32, u32)| form[p.0 as usize..p.1 as usize].to_string();
                params.iter().map(text).collect::<Vec<_>>().join("|")
            };
            signatures(code).into_iter().map(one).collect()
        };
        assert_eq!(
            show("def f(a: Tensor[f32, B, C], b: i64) -> i64"),
            ["a: Tensor[f32, B, C]|b: i64"]
        );
        assert_eq!(show("def P.m(self, x: f64)"), ["x: f64"]);
        assert_eq!(
            show("range(stop), range(start, stop)"),
            ["stop", "start|stop"]
        );
        assert_eq!(show("x.sum(), x.sum(axis)"), ["", "axis"]);
        assert_eq!(show("(variant) Shape.Circle(f64)"), ["f64"]);
        assert_eq!(show("(variant) Shape.Empty"), Vec::<String>::new());
    }
}
