//! Changes to the program: rename and quick fixes.

use std::collections::BTreeMap;

use lsp_types::{Position, Range, TextEdit};
use scepter_sema::Type;
use scepter_syntax::ast::{Item, Stmt, StmtKind};
use scepter_syntax::source::Source;
use scepter_syntax::stdlib;
use scepter_syntax::tokens::{RESERVED, keyword};
use serde_json::{Value, json};

use crate::analysis::{Analysis, Problem, Site, Workspace, module_name};
use crate::cursor::is_word;
use crate::features::{apply, diagnostic, uses_of, word_of};
use crate::index::{Kind, Sym, Use};
use crate::text::{self, key, library_name};

/// Edits by the path of the file, each list in the order of the text.
type Edits = BTreeMap<String, Vec<TextEdit>>;

fn workspace_edit(edits: &Edits) -> Value {
    let uri = |path: &String| text::uri_of(path).map(|u| u.as_str().to_string());
    let changes = edits
        .iter()
        .filter_map(|(path, e)| Some((uri(path)?, json!(e))));
    json!({ "changes": changes.collect::<serde_json::Map<_, _>>() })
}

// ---- rename ----

/// The name at an offset, if it can be renamed.
fn renamable(a: &Analysis, offset: usize) -> Result<&Use, String> {
    let u = a
        .index
        .at(a.global(offset))
        .ok_or("there is no name here")?;
    let Some(def) = a.index.defs.get(&u.sym) else {
        return Err("this name is part of the language".to_string());
    };
    if def.kind == Kind::Module {
        return Err("a module has the name of its file: rename the file".to_string());
    }
    if a.site(&u.sym)
        .is_none_or(|s| library_name(&s.path).is_some())
    {
        return Err("this name belongs to the standard library".to_string());
    }
    match word_of(a, u).as_str() {
        "self" => Err("`self` always has this name".to_string()),
        "main" if def.kind == Kind::Function => {
            Err("a program starts at the function called `main`".to_string())
        }
        name @ ("__enter__" | "__exit__") if def.kind == Kind::Method => {
            Err(format!("`with` calls the method with the name `{name}`"))
        }
        _ => Ok(u),
    }
}

pub fn prepare_rename(a: &Analysis, offset: usize) -> Result<Value, String> {
    let u = renamable(a, offset)?;
    Ok(json!({ "range": a.range(u.span), "placeholder": word_of(a, u) }))
}

fn check_name(new: &str) -> Result<(), String> {
    let starts = new.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    if !starts || !new.chars().all(is_word) {
        return Err(format!(
            "`{new}` is not a name: use letters, digits and `_`"
        ));
    }
    if keyword(new).is_some() || RESERVED.contains(&new) {
        return Err(format!("`{new}` is a word of the language"));
    }
    Ok(())
}

/// The problems of a file, without their places (a rename moves them).
fn codes(a: &Analysis) -> Vec<&'static str> {
    a.problems.iter().map(|p| p.what.code).collect()
}

/// Rename what is at an offset, everywhere. The result is tried out first: if the compiler then finds
/// something new, or the name has become one with another, nothing is changed.
pub fn rename(ws: &Workspace, a: &Analysis, offset: usize, new: &str) -> Result<Value, String> {
    let u = renamable(a, offset)?;
    check_name(new)?;
    let old = word_of(a, u);
    if new == old {
        return Ok(workspace_edit(&Edits::new()));
    }
    let target = a.site(&u.sym).ok_or("there is no definition")?;
    let is_local = matches!(u.sym, Sym::Local(_));
    // In a file that does not parse, some uses cannot be seen.
    let mut concerned: Vec<String> = vec![a.path().to_string()];
    if !is_local {
        let uses = |p: &&String| ws.read(p).is_some_and(|t| t.contains(&old));
        concerned.extend(ws.files().iter().filter(uses).cloned());
    }
    for b in concerned.iter().filter_map(|p| ws.analysis(p)) {
        let hides = |p: &&Problem| {
            let broken = p.what.code < "E03" || matches!(p.what.code, "E0306" | "E0307");
            broken && concerned.iter().any(|c| key(c) == key(&p.path))
        };
        if let Some(p) = b
            .problems
            .iter()
            .find(hides)
            .filter(|_| b.reads(&target.path))
        {
            return Err(format!("{} has a syntax error: fix it first", p.path));
        }
    }

    let places = uses_of(ws, a, u);
    let mut edits = Edits::new();
    for site in &places {
        let edit = TextEdit::new(site.range, new.to_string());
        edits.entry(site.path.clone()).or_default().push(edit);
    }
    let mut texts = Vec::new();
    for (path, e) in &mut edits {
        e.sort_by_key(|e| (e.range.start.line, e.range.start.character));
        e.dedup();
        let text = ws.read(path).ok_or("a file is gone")?;
        texts.push((path.clone(), apply(&text, e)));
    }
    let trial = ws.trial(texts);
    let clash = || format!("`{new}` already means something else here");
    for path in edits.keys() {
        let (before, after) = (ws.analysis(path), trial.analysis(path));
        let same = before
            .zip(after)
            .is_some_and(|(b, c)| codes(&b) == codes(&c));
        if !same {
            return Err(clash());
        }
    }
    let moved = moved(&edits[&target.path], &target, new);
    let after = trial.analysis(&target.path).ok_or_else(clash)?;
    let at = after.global(text::offset(after.source(), moved));
    let now = after
        .index
        .at(at)
        .map_or(0, |u| uses_of(&trial, &after, u).len());
    if now != places.len() {
        return Err(clash());
    }
    Ok(workspace_edit(&edits))
}

/// Where the definition starts after the edits before it on the same line.
fn moved(edits: &[TextEdit], target: &Site, new: &str) -> Position {
    let at = target.range.start;
    let mut column = i64::from(at.character);
    for e in edits {
        let r = e.range;
        if r.start.line == at.line && r.start.character < at.character {
            column += new.len() as i64 - i64::from(r.end.character - r.start.character);
        }
    }
    Position::new(at.line, column as u32)
}

// ---- quick fixes ----

/// What can be done about the problems that touch a range.
pub fn code_actions(ws: &Workspace, a: &Analysis, range: Range) -> Vec<Value> {
    let touches = |p: &&Problem| {
        let own = key(&p.path) == key(a.path());
        own && p.range.start <= range.end && range.start <= p.range.end
    };
    let mut out = Vec::new();
    for p in a.problems.iter().filter(touches) {
        let fixes = fixes(ws, a, p);
        for (k, (title, edit)) in fixes.into_iter().enumerate() {
            let edits = Edits::from([(a.path().to_string(), vec![edit])]);
            out.push(json!({
                "title": title,
                "kind": "quickfix",
                "diagnostics": [diagnostic(p, a)],
                "isPreferred": k == 0,
                "edit": workspace_edit(&edits),
            }));
        }
    }
    out
}

/// The texts between backticks.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

fn fixes(ws: &Workspace, a: &Analysis, p: &Problem) -> Vec<(String, TextEdit)> {
    let source = a.source();
    let span = |at: Position| text::offset(source, at);
    let (from, to) = (span(p.range.start), span(p.range.end));
    let code: String = source.chars()[from..to].iter().collect();
    let help = p.what.help.as_str();
    let mut out = Vec::new();

    // "did you mean `total`?": the underlined part can be more than the name (`totl=1.0`).
    if let Some(better) = help
        .strip_prefix("did you mean ")
        .and_then(|h| quoted(h).next())
    {
        let wrong = quoted(&p.what.title).find_map(|name| Some((name, word_in(&code, name)?)));
        if let Some((wrong, at)) = wrong {
            let start = from + at;
            let range = text::range(source, source.span(start, start + wrong.chars().count()));
            let edit = TextEdit::new(range, better.to_string());
            out.push((format!("Change to `{better}`"), edit));
        }
    }
    match p.what.code {
        "E0301" => {
            for line in quoted(&p.what.title).flat_map(|name| imports_for(ws, a, name)) {
                out.push((format!("Add `{line}`"), add_import(a, &line)));
            }
        }
        // "... `f64(x)`": a conversion around the value.
        "E0401" => {
            let call = quoted(help).last().and_then(|c| c.strip_suffix("(x)"));
            if let Some(name) = call {
                let edit = TextEdit::new(p.range, format!("{name}({code})"));
                out.push((format!("Convert with `{name}(...)`"), edit));
            }
        }
        "E0419" => {
            if let Some(method) = help.strip_prefix("convert it with ") {
                let simple = code.chars().all(|c| is_word(c) || c == '.');
                let value = if simple { code } else { format!("({code})") };
                let edit = TextEdit::new(p.range, format!("{value}{method}"));
                out.push((format!("Convert with `{method}`"), edit));
            }
        }
        "E0405" => out.extend(missing_cases(a, a.global(from))),
        _ => {}
    }
    out
}

/// The position of a whole word in a text, in characters.
fn word_in(text: &str, word: &str) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let word: Vec<char> = word.chars().collect();
    let edge = |c: Option<&char>| !c.is_some_and(|c| is_word(*c));
    (0..=chars.len().checked_sub(word.len())?).find(|i| {
        let end = i + word.len();
        let before = i.checked_sub(1).and_then(|k| chars.get(k));
        chars[*i..end] == word[..] && edge(before) && edge(chars.get(end))
    })
}

// ---- a missing import ----

/// The lines that would make `name` known.
fn imports_for(ws: &Workspace, a: &Analysis, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (file, _) in stdlib::FILES {
        let module = module_name(file);
        match module.rsplit_once('.') {
            Some((package, last)) if last == name => {
                out.push(format!("from {package} import {last}"));
            }
            None if module == name => out.push(format!("import {module}")),
            _ => {}
        }
    }
    let Some((dir, _)) = a.path().rsplit_once('/') else {
        return out;
    };
    for path in ws.files().iter().filter(|p| *p != a.path()) {
        let inside = path.strip_prefix(dir).and_then(|p| p.strip_prefix('/'));
        let Some(inside) = inside.filter(|_| library_name(path).is_none()) else {
            continue;
        };
        let module = module_name(inside);
        if module == name {
            out.push(format!("import {module}"));
        }
        let defines = |line: &str| {
            let words = ["def ", "struct ", "model ", "enum ", ""];
            let mut rest = words.iter().filter_map(|w| line.strip_prefix(w));
            rest.any(|r| {
                r.strip_prefix(name)
                    .is_some_and(|r| r.starts_with(['(', ':']))
            })
        };
        if ws.read(path).is_some_and(|t| t.lines().any(defines)) && out.len() < 8 {
            out.push(format!("from {module} import {name}"));
        }
    }
    out
}

/// Behind the last import, or in front of the first definition and its comments.
fn add_import(a: &Analysis, line: &str) -> TextEdit {
    let source = a.source();
    let start_of = |line: usize| Range::new(position(line), position(line));
    let imports = a.outline.iter().rev();
    let last = imports
        .filter(|i| matches!(i, Item::Import { .. }))
        .map(|i| i.span().line)
        .next();
    if let Some(last) = last {
        return TextEdit::new(start_of(last + 1), format!("{line}\n"));
    }
    // The comment about the file stays above; one that touches the first definition belongs to that.
    let blank = |n: usize| source.line_text(n).trim().is_empty();
    let lines = 1..=source.line_count();
    let comments = lines
        .clone()
        .take_while(|n| source.line_text(*n).starts_with('#'));
    let below = comments.count() + 1;
    if below == 1 || !blank(below) {
        return TextEdit::new(
            start_of(1),
            format!(
                "{line}


"
            ),
        );
    }
    let next = lines.skip(below).find(|n| !blank(*n)).unwrap_or(below);
    let gap = Range::new(position(below), position(next));
    TextEdit::new(
        gap,
        format!(
            "
{line}


"
        ),
    )
}

/// The start of a line, counted from 1.
fn position(line: usize) -> Position {
    Position::new(line as u32 - 1, 0)
}

// ---- missing cases ----

/// Call `f` with every `match` of a list of statements, the outer ones first.
fn walk<'a>(stmts: &'a [Stmt], f: &mut dyn FnMut(&'a Stmt)) {
    for s in stmts {
        match &s.kind {
            StmtKind::Match { cases, .. } => {
                f(s);
                cases.iter().for_each(|c| walk(&c.body, f));
            }
            StmtKind::If { body, orelse, .. } => {
                walk(body, f);
                walk(orelse, f);
            }
            StmtKind::Try { body, handler, .. } => {
                walk(body, f);
                walk(handler, f);
            }
            StmtKind::While { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::With { body, .. }
            | StmtKind::Comptime(body) => walk(body, f),
            _ => {}
        }
    }
}

/// Every `match` of the file.
pub fn matches(a: &Analysis) -> Vec<&Stmt> {
    let mut out = Vec::new();
    let mut add = |s| out.push(s);
    for item in &a.outline {
        match item {
            Item::Func(f) => walk(&f.body, &mut add),
            Item::Struct(s) => s.methods.iter().for_each(|m| walk(&m.body, &mut add)),
            _ => {}
        }
    }
    out
}

/// What the value that starts at an offset can be: the patterns, each with how many values it carries.
pub fn patterns(a: &Analysis, subject: usize) -> Vec<(String, usize)> {
    let ty = a.index.exprs.iter().find(|e| e.0.start == subject);
    match ty.map(|e| &e.1) {
        Some(Type::Prim(scepter_sema::Prim::Bool)) => {
            vec![("True".to_string(), 0), ("False".to_string(), 0)]
        }
        Some(t) => {
            let variants = a.checked.variants_of(t).into_iter().flatten();
            variants.map(|(name, p)| (name, p.len())).collect()
        }
        None => vec![],
    }
}

/// `Rect(_, _)`
pub fn pattern(name: &str, values: usize) -> String {
    match values {
        0 => name.to_string(),
        n => format!("{name}({})", vec!["_"; n].join(", ")),
    }
}

fn missing_cases(a: &Analysis, subject: usize) -> Vec<(String, TextEdit)> {
    let is_it = |s: &&Stmt| matches!(&s.kind, StmtKind::Match { subject: e, .. } if e.span.start == subject);
    let Some(found) = matches(a).into_iter().find(is_it) else {
        return Vec::new();
    };
    let StmtKind::Match { cases, .. } = &found.kind else {
        return Vec::new();
    };
    let Some(last) = cases.last() else {
        return Vec::new();
    };
    let source = a.source();
    let written = |c: &scepter_syntax::ast::Case| {
        let text = source.slice(a.local(c.pattern.span));
        let name = text.split('(').next().unwrap_or("").trim().to_string();
        name.rsplit('.').next().unwrap_or("").to_string()
    };
    let have: Vec<String> = cases.iter().map(written).collect();
    let missing: Vec<String> = patterns(a, subject)
        .into_iter()
        .filter(|(name, _)| !have.contains(name))
        .map(|(name, values)| pattern(&name, values))
        .collect();

    // Below the last case, indented like it.
    let end = a.end_of(last.span.start) - a.global(0);
    let line = source.span(end, end).line;
    let at = source.line_start(line) + source.line_chars(line).len();
    let at = text::range(source, source.span(at, at));
    let outer = " ".repeat(last.span.col - 1);
    let body = step(source, last.span.line, last.span.col - 1);
    let add = |patterns: &[String]| {
        let case = |p: &String| format!("\n{outer}case {p}:\n{outer}{body}pass");
        TextEdit::new(at, patterns.iter().map(case).collect::<String>())
    };
    let rest = ("Add `case _:`".to_string(), add(&["_".to_string()]));
    if missing.is_empty() {
        return vec![rest];
    }
    let title = if missing.len() == 1 {
        format!("Add `case {}:`", missing[0])
    } else {
        format!("Add the {} missing cases", missing.len())
    };
    vec![(title, add(&missing)), rest]
}

/// How much deeper the block below a line is.
fn step(source: &Source, line: usize, own: usize) -> String {
    let below = source.line_text(line + 1);
    let indent = below.len() - below.trim_start().len();
    " ".repeat(if indent > own { indent - own } else { 4 })
}
