//! What an editor can ask about a file: one function per request, from an [`Analysis`] to the answer.

use std::rc::Rc;

use lsp_types::{
    CodeDescription, DiagnosticRelatedInformation, DiagnosticSeverity, DocumentHighlight,
    DocumentHighlightKind, DocumentSymbol, Hover, HoverContents, Location, MarkupContent,
    MarkupKind, NumberOrString, Position, Range, SymbolInformation, SymbolKind, TextEdit,
};
use scepter_sema::Type;
use scepter_syntax::ast::{FuncDef, Item};
use scepter_syntax::fmt::{format, same_program};
use scepter_syntax::source::{Source, Span};

use crate::analysis::{Analysis, Problem, Site, Workspace};
use crate::builtins;
use crate::index::{Kind, Sym, Use};
use crate::text;

fn location(site: Site) -> Option<Location> {
    Some(Location::new(text::uri_of(&site.path)?, site.range))
}

// ---- diagnostics ----

/// A problem as the editor shows it: the text of `scepter check`, without the source line.
pub fn diagnostic(p: &Problem, a: &Analysis) -> lsp_types::Diagnostic {
    let d = &p.what;
    let mut message = d.title.clone();
    if !d.label.is_empty() {
        message.push_str(&format!(": {}", d.label));
    }
    if !p.help.is_empty() {
        message.push_str(&format!("\nhelp: {}", p.help));
    }
    let mut range = p.range;
    if range.end <= range.start {
        range.end = Position::new(range.start.line, range.start.character + 1); // something to see
    }
    lsp_types::Diagnostic {
        range,
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(NumberOrString::String(d.code.to_string())),
        // The code is a link in the editor.
        code_description: page_of(d.code),
        source: Some("scepter".to_string()),
        message,
        related_information: related(p, a),
        ..Default::default()
    }
}

/// The part of docs/errors.md about a code. The end of the address is made by GitHub from the title: `### E0401: mismatched types`.
fn page_of(code: &str) -> Option<CodeDescription> {
    const TEXT: &str = include_str!("../../../docs/errors.md");
    let start = TEXT.find(&format!("\n### {code}: "))? + "\n### ".len();
    let title = TEXT[start..].lines().next()?.to_lowercase();
    let kept = title
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c));
    let part: String = kept.map(|c| if c == ' ' { '-' } else { c }).collect();
    let page = "https://github.com/aaronmcgeo/Scepter/blob/main/docs/errors.md";
    let href = format!("{page}#{part}").parse().ok()?;
    Some(CodeDescription { href })
}

/// "`x` is already defined": show where.
fn related(p: &Problem, a: &Analysis) -> Option<Vec<DiagnosticRelatedInformation>> {
    if p.what.code != "E0302" {
        return None;
    }
    let name = p.what.title.split('`').nth(1)?;
    let sym = Sym::Item(name.to_string());
    let site = a.site(&sym)?;
    if site.path == p.path && site.range == p.range {
        return None;
    }
    Some(vec![DiagnosticRelatedInformation {
        location: location(site)?,
        message: format!("`{name}` is defined here first"),
    }])
}

// ---- hover ----

pub fn hover(a: &Analysis, offset: usize) -> Option<Hover> {
    let answer = |code: String, doc: &str, span: Span| {
        let mut value = format!("```scepter\n{code}\n```");
        if !doc.is_empty() {
            value.push_str(&format!("\n\n{doc}"));
        }
        let kind = MarkupKind::Markdown;
        Hover {
            contents: HoverContents::Markup(MarkupContent { kind, value }),
            range: Some(a.range(span)),
        }
    };
    let offset = a.global(offset);
    if let Some(u) = a.index.at(offset)
        && let Some((code, doc)) = describe(a, u)
    {
        return Some(answer(code, &doc, u.span));
    }
    let (span, ty) = a.index.expr_at(offset)?;
    Some(answer(ty.to_string(), "", *span))
}

/// The declaration of a name, with the type it has at this use, and its documentation.
pub fn describe(a: &Analysis, u: &Use) -> Option<(String, String)> {
    if let Some(def) = a.index.defs.get(&u.sym) {
        let ty = u.ty.as_ref().or(def.ty.as_ref());
        let code = match (def.kind, ty) {
            (Kind::Dimension, _) => format!("{}: i64", def.text),
            (Kind::Variable | Kind::Parameter, Some(t)) => format!("{}: {t}", def.text),
            _ => def.text.clone(),
        };
        return Some((code, a.doc(&u.sym)));
    }
    match &u.sym {
        Sym::Builtin(name) => builtins::describe(name),
        Sym::Method(family, name) => {
            let (code, doc) = builtins::describe_method(family, name)?;
            Some((code, doc))
        }
        _ => None,
    }
}

// ---- where things are ----

pub fn definition(a: &Analysis, offset: usize) -> Option<Location> {
    let u = a.index.at(a.global(offset))?;
    location(a.site(&u.sym)?)
}

/// Where the type of what is at an offset is defined; for a list, the type of its items.
pub fn type_definition(a: &Analysis, offset: usize) -> Option<Location> {
    let offset = a.global(offset);
    let of_name = a.index.at(offset).and_then(|u| {
        let def = a.index.defs.get(&u.sym);
        u.ty.clone().or_else(|| def.and_then(|d| d.ty.clone()))
    });
    let mut ty = of_name.or_else(|| a.index.expr_at(offset).map(|e| e.1.clone()))?;
    loop {
        ty = match ty {
            Type::Struct(name) | Type::Enum(name) => return location(a.site(&Sym::Item(name))?),
            Type::List(t) | Type::Option(t) | Type::Set(t) => *t,
            Type::Result(t, _) | Type::Dict(_, t) => *t,
            _ => return None,
        };
    }
}

/// Every use of a name in the workspace, its definition included.
pub fn uses_of(ws: &Workspace, a: &Analysis, u: &Use) -> Vec<Site> {
    let here = |a: &Analysis, v: &Use| Site {
        path: a.path().to_string(),
        range: a.range(v.span),
    };
    let Some(target) = a.site(&u.sym) else {
        // Built in: only the uses in this file.
        let same = a.index.uses.iter().filter(|v| v.sym == u.sym);
        return same.map(|v| here(a, v)).collect();
    };
    let look = |a: &Analysis| -> Vec<Site> {
        let is_it = |v: &&Use| a.site(&v.sym).as_ref() == Some(&target);
        let same = a.index.uses.iter().filter(is_it);
        same.map(|v| here(a, v)).collect()
    };
    if matches!(u.sym, Sym::Local(_)) {
        return look(a);
    }
    let word = word_of(a, u);
    let mut found = Vec::new();
    for path in ws.files().iter() {
        if ws.read(path).is_some_and(|t| t.contains(&word))
            && let Some(other) = ws.analysis(path)
        {
            found.extend(look(&other));
        }
    }
    let is_here = |p: &String| text::key(p) == text::key(a.path());
    if !ws.files().iter().any(is_here) {
        found.extend(look(a)); // a file outside the workspace
    }
    found
}

/// The word that has to be in every file that uses a name; for a module, the last part of it.
pub fn word_of(a: &Analysis, u: &Use) -> String {
    let name = a.source().slice(a.local(u.span));
    name.rsplit('.').next().unwrap_or(&name).to_string()
}

/// Every use of what is at an offset: the file and the range of each.
pub fn references(ws: &Workspace, a: &Analysis, offset: usize, declaration: bool) -> Vec<Location> {
    let Some(u) = a.index.at(a.global(offset)) else {
        return Vec::new();
    };
    let mut found = uses_of(ws, a, u);
    if !declaration {
        let target = a.site(&u.sym);
        found.retain(|s| Some(s) != target.as_ref());
    }
    found.into_iter().filter_map(location).collect()
}

pub fn highlights(a: &Analysis, offset: usize) -> Vec<DocumentHighlight> {
    let Some(u) = a.index.at(a.global(offset)) else {
        return Vec::new();
    };
    let same = a.index.uses.iter().filter(|v| v.sym == u.sym);
    same.map(|v| DocumentHighlight {
        range: a.range(v.span),
        kind: Some(if v.write {
            DocumentHighlightKind::WRITE
        } else {
            DocumentHighlightKind::READ
        }),
    })
    .collect()
}

// ---- outlines ----

#[allow(deprecated)] // the field `deprecated` has to be there
fn symbol(
    a: &Analysis,
    name: &str,
    detail: Option<String>,
    kind: SymbolKind,
    span: Span,
    name_span: Span,
) -> DocumentSymbol {
    let whole = Span {
        end: a.end_of(span.start).max(name_span.end),
        ..span
    };
    DocumentSymbol {
        name: name.to_string(),
        detail,
        kind,
        tags: None,
        deprecated: None,
        range: a.range(whole),
        selection_range: a.range(name_span),
        children: None,
    }
}

fn function(a: &Analysis, f: &FuncDef, kind: SymbolKind) -> DocumentSymbol {
    // What is written between the name and the colon, on one line.
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| match &p.ty {
            Some(t) => format!("{}: {}", p.name, a.source().slice(a.local(t.span))),
            None => p.name.clone(),
        })
        .collect();
    let ret = f.ret.as_ref().map_or(String::new(), |t| {
        format!(" -> {}", a.source().slice(a.local(t.span)))
    });
    let detail = format!("({}){ret}", params.join(", "));
    symbol(a, &f.name, Some(detail), kind, f.span, f.name_span)
}

pub fn document_symbols(a: &Analysis) -> Vec<DocumentSymbol> {
    let mut out = Vec::new();
    let named = |span: Span, name: &str| Span {
        end: span.start + name.chars().count(),
        ..span
    };
    for item in &a.outline {
        out.push(match item {
            Item::Import { .. } => continue,
            Item::Func(f) if f.top_level => continue,
            Item::Func(f) => function(a, f, SymbolKind::FUNCTION),
            Item::Struct(s) => {
                let kind = if s.is_model {
                    SymbolKind::CLASS
                } else {
                    SymbolKind::STRUCT
                };
                let mut whole = symbol(a, &s.name, None, kind, s.span, s.name_span);
                let fields = s.fields.iter().map(|f| {
                    let detail = a.source().slice(a.local(f.ty.span));
                    let name = named(f.span, &f.name);
                    symbol(a, &f.name, Some(detail), SymbolKind::FIELD, f.span, name)
                });
                let methods = s.methods.iter();
                let methods = methods.map(|m| function(a, m, SymbolKind::METHOD));
                whole.children = Some(fields.chain(methods).collect());
                whole
            }
            Item::Enum(e) => {
                let mut whole = symbol(a, &e.name, None, SymbolKind::ENUM, e.span, e.name_span);
                let variants = e.variants.iter();
                let variants = variants
                    .map(|v| symbol(a, &v.name, None, SymbolKind::ENUM_MEMBER, v.span, v.span));
                whole.children = Some(variants.collect());
                whole
            }
            Item::Const(c) => {
                let detail = Some(a.source().slice(a.local(c.ty.span)));
                symbol(
                    a,
                    &c.name,
                    detail,
                    SymbolKind::CONSTANT,
                    c.span,
                    c.name_span,
                )
            }
        });
    }
    out
}

/// The definitions of the workspace whose names contain the letters of `query` in their order.
#[allow(deprecated)]
pub fn workspace_symbols(ws: &Workspace, query: &str) -> Vec<SymbolInformation> {
    let query = query.to_lowercase();
    let fits = |name: &str| {
        let mut letters = name.chars().flat_map(char::to_lowercase);
        query.chars().all(|q| letters.any(|l| l == q))
    };
    let mut out = Vec::new();
    for path in ws.files().iter() {
        let Some(uri) = text::uri_of(path) else {
            continue;
        };
        let Some(a) = ws.analysis(path) else {
            continue;
        };
        for s in document_symbols(&a) {
            let inner = s.children.iter().flatten().map(|c| (c, Some(&s.name)));
            for (s, container) in std::iter::once((&s, None)).chain(inner) {
                if fits(&s.name) && out.len() < 1000 {
                    out.push(SymbolInformation {
                        name: s.name.clone(),
                        kind: s.kind,
                        tags: None,
                        deprecated: None,
                        location: Location::new(uri.clone(), s.selection_range),
                        container_name: container.cloned(),
                    });
                }
            }
        }
    }
    out
}

// ---- formatting ----

/// The edits that format a file, or only the lines of `within`. None: it has a syntax error.
pub fn formatting(source: &Source, within: Option<Range>) -> Option<Vec<TextEdit>> {
    let new = format(source).ok()?;
    let mut edits = line_edits(source, &new);
    if let Some(range) = within {
        // A selection that ends at the start of a line does not mean that line.
        let last = if range.end.character == 0 && range.end.line > range.start.line {
            range.end.line - 1
        } else {
            range.end.line
        };
        edits.retain(|e| {
            let (from, to) = (e.range.start.line, e.range.end.line);
            let reaches = to > range.start.line || from == to && from == range.start.line;
            from <= last && (reaches || e.range.end.character > 0)
        });
        // Part of a file can be indented differently from the rest: then it cannot be changed alone.
        let old: String = source.chars().iter().collect();
        if !same_program(source, &Source::new("", &apply(&old, &edits))) {
            return None;
        }
    }
    Some(edits)
}

/// Apply edits that do not overlap, given in order.
pub fn apply(text: &str, edits: &[TextEdit]) -> String {
    let last_first = edits.iter().rev();
    last_first.fold(text.to_string(), |t, e| {
        text::replace(&t, Some(e.range), &e.new_text)
    })
}

/// Edits of whole lines, so that the cursor and the lines that stay do not move.
fn line_edits(source: &Source, new: &str) -> Vec<TextEdit> {
    let old: String = source.chars().iter().collect();
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let mut edits: Vec<TextEdit> = Vec::new();
    for (from, to, lines) in changes(&a, &b) {
        let at = |line: usize| match a.get(line) {
            Some(_) => Position::new(line as u32, 0),
            None => text::position(source, source.len()),
        };
        edits.push(TextEdit::new(Range::new(at(from), at(to)), lines.concat()));
    }
    edits
}

/// The parts that differ: lines `from..to` of `a` become the given lines of `b`.
fn changes<'b>(a: &[&str], b: &'b [&'b str]) -> Vec<(usize, usize, &'b [&'b str])> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[start..], &b[start..]);
    let backwards = x.iter().rev().zip(y.iter().rev());
    let same_end = backwards.take_while(|(p, q)| p == q).count();
    let (x, y) = (&x[..x.len() - same_end], &y[..y.len() - same_end]);
    let (n, m) = (x.len(), y.len());
    if n == 0 && m == 0 {
        return Vec::new();
    }
    if n * m > 4_000_000 {
        return vec![(start, start + n, y)]; // too much to compare: replace it all
    }
    // The longest common subsequence: length[i][j] for x[i..] and y[j..].
    let mut length = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            length[i][j] = if x[i] == y[j] {
                length[i + 1][j + 1] + 1
            } else {
                length[i + 1][j].max(length[i][j + 1])
            };
        }
    }
    let (mut out, mut i, mut j) = (Vec::new(), 0, 0);
    while i < n || j < m {
        let (from, to) = (i, j);
        while (i < n || j < m) && !(i < n && j < m && x[i] == y[j]) {
            if j == m || i < n && length[i + 1][j] >= length[i][j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        if (from, to) != (i, j) {
            out.push((start + from, start + i, &y[to..j]));
        }
        while i < n && j < m && x[i] == y[j] {
            i += 1;
            j += 1;
        }
    }
    out
}

/// Everything the editor should show for the open documents: for each file, its problems.
pub fn all_problems(ws: &Workspace) -> Vec<(String, Vec<lsp_types::Diagnostic>)> {
    let mut out: Vec<(String, Vec<lsp_types::Diagnostic>)> = Vec::new();
    let mut paths: Vec<&String> = ws.docs.values().map(|d| &d.path).collect();
    paths.sort();
    for path in paths {
        let Some(a) = ws.analysis(path) else {
            continue;
        };
        add(&mut out, path, None);
        for p in &a.problems {
            // An open file speaks for itself; one that is not open is shown by those that import it.
            let own = text::key(&p.path) == text::key(path);
            if own || !ws.docs.contains_key(&text::key(&p.path)) {
                add(&mut out, &p.path, Some(diagnostic(p, &a)));
            }
        }
    }
    out
}

fn add(
    out: &mut Vec<(String, Vec<lsp_types::Diagnostic>)>,
    path: &str,
    d: Option<lsp_types::Diagnostic>,
) {
    let known = out
        .iter()
        .position(|(p, _)| text::key(p) == text::key(path));
    let at = known.unwrap_or_else(|| {
        out.push((path.to_string(), Vec::new()));
        out.len() - 1
    });
    if let Some(d) = d
        && !out[at].1.contains(&d)
    {
        out[at].1.push(d);
    }
}

/// Shared with the server: an analysis is cheap to keep.
pub type Shared = Rc<Analysis>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_turn_the_old_text_into_the_new_one() {
        let texts = [
            "",
            "a\n",
            "a\nb\nc\n",
            "a\nc\n",
            "x\na\nb\ny\nc\nz",
            "c\nb\na\n",
            "\n\n",
        ];
        for old in texts {
            for new in texts {
                let edits = line_edits(&Source::new("", old), new);
                assert_eq!(apply(old, &edits), new, "from {old:?}");
            }
        }
    }

    #[test]
    fn only_changed_lines_are_edited() {
        let source = Source::new("t.scep", "def main():\n    x=1\n    y = 2\n    z=3\n");
        let all = formatting(&source, None).unwrap();
        assert_eq!(all.len(), 2);
        let line = |n| Range::new(Position::new(n, 0), Position::new(n, 3));
        let some = formatting(&source, Some(line(3))).unwrap();
        assert_eq!(some.len(), 1);
        assert_eq!(some[0].new_text, "    z = 3\n");
        assert_eq!(formatting(&source, Some(line(2))).unwrap(), vec![]);
    }

    #[test]
    fn a_range_is_not_formatted_when_that_would_change_the_program() {
        let source = Source::new("t.scep", "def main():\n  x = 1\n\n  y = 2\n");
        let second = Range::new(Position::new(3, 0), Position::new(3, 5));
        assert!(formatting(&source, Some(second)).is_none());
        assert!(formatting(&source, None).is_some());
        assert!(formatting(&Source::new("t.scep", "def ("), None).is_none());
    }
}
