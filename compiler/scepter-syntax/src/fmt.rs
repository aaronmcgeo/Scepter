//! `scepter fmt`: the one layout of Scepter source (DQ-61), close to Black and ruff.
//!
//! The formatter works on tokens, not on the tree: it chooses the white space between them, adds or
//! removes the comma after the last item of a bracket, and changes nothing else. Parentheses and the
//! spelling of numbers stay as they were written. Three steps:
//!
//! 1. every logical line becomes a small document ([`Doc`]): text, and places where it may break;
//! 2. the document is printed: a bracket stays on one line when it fits in [`WIDTH`] columns, else its
//!    content moves to a line of its own, and when that is too long too, each item does;
//! 3. indentation and blank lines are put around the lines.
//!
//! At the end the result is read again: if anything but white space and those commas differs from the
//! input, the caller gets an error and not the text.

use crate::diagnostics::CompileError;
use crate::lexer::lex;
use crate::parser::parse_tolerant;
use crate::source::Source;
use crate::tokens::{Token, TokenKind};

use TokenKind as K;

/// Lines are broken so that the code fits in this many columns. A comment at the end does not count.
pub const WIDTH: usize = 100;
const INDENT: usize = 4;

#[derive(Debug)]
pub enum FmtError {
    /// The file has an error: it is not formatted.
    Syntax(CompileError),
    /// A bug in the formatter: the result would have been another program.
    Changed,
}

/// The formatted text of a file.
pub fn format(source: &Source) -> Result<String, FmtError> {
    let tokens = lex(source).map_err(FmtError::Syntax)?;
    // `main` with statements beside it is a mistake, but one that can be formatted.
    let (_, mut diagnostics) = parse_tolerant(tokens.clone(), 0);
    diagnostics.retain(|d| d.code != "E0304");
    if !diagnostics.is_empty() {
        return Err(FmtError::Syntax(CompileError { diagnostics }));
    }
    let out = layout(source, &tokens);
    let again = Source::new(&source.name, &out);
    if same_program(source, &again) {
        Ok(out)
    } else {
        Err(FmtError::Changed)
    }
}

/// Do two texts consist of the same tokens and comments? (A comma that closes a list does not count.)
pub fn same_program(a: &Source, b: &Source) -> bool {
    match (lex(a), lex(b)) {
        (Ok(x), Ok(y)) => essence(a, &x) == essence(b, &y),
        _ => false,
    }
}

// ---- comments ----

#[derive(Clone, Debug)]
struct Comment {
    text: String,
    /// It has a line to itself; otherwise it follows code.
    own_line: bool,
    /// How far it is indented (for a comment on a line of its own).
    col: usize,
    blank_before: bool,
}

/// A token with the comments between the token before it and itself.
struct Tok<'a> {
    token: &'a Token,
    comments: Vec<Comment>,
    /// For an opening bracket or a comma: the comment that follows it on its line.
    beside: Option<String>,
    /// There is an empty line directly above.
    blank_before: bool,
    /// Written after a space, when it does not start a line.
    space: bool,
}

impl Tok<'_> {
    fn kind(&self) -> K {
        self.token.kind
    }
}

fn is_structure(kind: K) -> bool {
    matches!(kind, K::NEWLINE | K::INDENT | K::DEDENT)
}

/// `#note` becomes `# note`; `##` (documentation) and `#!` stay.
fn comment_text(chars: &[char]) -> String {
    let text: String = chars.iter().collect();
    let text = text.trim_end();
    match text.chars().nth(1) {
        Some(c) if !c.is_whitespace() && c != '#' && c != '!' => format!("# {}", &text[1..]),
        _ => text.to_string(),
    }
}

/// What stands between two tokens: only white space and comments can.
fn gap(source: &Source, start: usize, end: usize) -> (Vec<Comment>, bool) {
    let mut comments = Vec::new();
    // Is this line of the gap the rest of a line with code? And was the line above empty?
    let (mut after_code, mut blank) = (start > 0, false);
    let chars = &source.chars()[start..end];
    let mut lines = chars.split(|c| *c == '\n').peekable();
    while let Some(line) = lines.next() {
        let last = lines.peek().is_none();
        match line.iter().position(|c| *c == '#') {
            Some(col) => {
                comments.push(Comment {
                    text: comment_text(&line[col..]),
                    own_line: !after_code,
                    col,
                    blank_before: blank,
                });
                blank = false;
            }
            None if !after_code && !last => blank = true,
            None => {}
        }
        after_code = false;
    }
    (comments, blank)
}

/// Everything that must survive formatting: tokens without the commas that close a list, and comments.
fn essence(source: &Source, tokens: &[Token]) -> Vec<(K, String)> {
    let mut all: Vec<(K, String)> = Vec::new();
    let mut comments = Vec::new();
    let mut end = 0;
    // For each open bracket: is it an index, and how many commas are in it? `d[1,]` is not `d[1]`.
    let mut open: Vec<(bool, usize)> = Vec::new();
    for t in tokens {
        match t.kind {
            K::LPAREN | K::LBRACKET => {
                let after_value = all.last().is_some_and(|l| ends_value(l.0));
                open.push((t.kind == K::LBRACKET && after_value, 0));
            }
            K::COMMA => open.iter_mut().last().into_iter().for_each(|o| o.1 += 1),
            K::RPAREN | K::RBRACKET => {
                let one_part = open.pop() == Some((true, 1));
                if !one_part && all.last().is_some_and(|l| l.0 == K::COMMA) {
                    all.pop();
                }
            }
            _ => {}
        }
        if !is_structure(t.kind) {
            let found = gap(source, end, t.span.start).0;
            comments.extend(found.into_iter().map(|c| (K::EOF, c.text)));
            end = t.span.end;
        }
        all.push((t.kind, t.text.clone()));
    }
    all.extend(comments);
    all
}

// ---- documents ----

/// Text with the places where it may be broken into lines.
enum Doc {
    Text(String),
    /// A space, or a new line when the group around it is broken.
    Line,
    /// Nothing, or a new line when the group around it is broken.
    Soft,
    /// Text that is only there when the group around it is broken.
    IfBroken(&'static str),
    Indent(Vec<Doc>),
    /// On one line if it fits and is not `broken` from the start.
    Group {
        docs: Vec<Doc>,
        broken: bool,
    },
    /// A comment after code: the line ends here.
    Trailing(String),
    /// A comment on a line of its own.
    OwnLine(String),
}

fn has_break(docs: &[Doc]) -> bool {
    docs.iter().any(|d| match d {
        Doc::Trailing(_) | Doc::OwnLine(_) => true,
        Doc::Group { broken, .. } => *broken,
        Doc::Indent(docs) => has_break(docs),
        _ => false,
    })
}

fn group(docs: Vec<Doc>, broken: bool) -> Doc {
    let broken = broken || has_break(&docs);
    Doc::Group { docs, broken }
}

struct Printer {
    out: String,
    /// Columns used on the current line, without comments.
    col: usize,
    at_start: bool,
    /// A comment ended the line: whatever follows starts a new one.
    line_is_over: bool,
}

type Cmd<'d> = (usize, bool, &'d Doc); // indentation, on one line?, what

impl Printer {
    fn newline(&mut self, indent: usize) {
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n(' ', indent));
        self.col = indent;
        self.at_start = true;
        self.line_is_over = false;
    }

    fn text(&mut self, text: &str, indent: usize) {
        if self.line_is_over {
            self.newline(indent);
        }
        let text = if self.at_start {
            text.trim_start()
        } else {
            text
        };
        self.out.push_str(text);
        self.col += text.chars().count();
        self.at_start &= text.is_empty();
    }

    /// Does `docs` fit on this line, with what follows it up to the next place that can break?
    fn fits(&self, docs: &[Doc], rest: &[Cmd]) -> bool {
        let mut room = WIDTH.saturating_sub(self.col);
        let mut todo: Vec<(bool, &Doc)> = docs.iter().rev().map(|d| (true, d)).collect();
        let mut rest = rest.iter().rev();
        loop {
            let (flat, doc) = match todo.pop() {
                Some(next) => next,
                None => match rest.next() {
                    Some((_, flat, doc)) => (*flat, *doc),
                    None => return true,
                },
            };
            let used = match doc {
                Doc::Text(t) => t.chars().count(),
                Doc::Line if flat => 1,
                Doc::Soft | Doc::IfBroken(_) if flat => 0,
                Doc::IfBroken(t) => t.len(),
                Doc::Line | Doc::Soft | Doc::Trailing(_) | Doc::OwnLine(_) => return true,
                Doc::Indent(docs) | Doc::Group { docs, .. } => {
                    todo.extend(docs.iter().rev().map(|d| (flat, d)));
                    0
                }
            };
            if used > room {
                return false;
            }
            room -= used;
        }
    }

    fn print(&mut self, docs: &[Doc], indent: usize) {
        let mut todo: Vec<Cmd> = docs.iter().rev().map(|d| (indent, false, d)).collect();
        while let Some((indent, flat, doc)) = todo.pop() {
            match doc {
                Doc::Text(t) => self.text(t, indent),
                Doc::Line if flat => self.text(" ", indent),
                Doc::Soft if flat => {}
                Doc::Line | Doc::Soft => self.newline(indent),
                Doc::IfBroken(t) if !flat => self.text(t, indent),
                Doc::IfBroken(_) => {}
                Doc::Indent(docs) => {
                    todo.extend(docs.iter().rev().map(|d| (indent + INDENT, flat, d)));
                }
                Doc::Group { docs, broken } => {
                    let flat = !broken && (flat || self.fits(docs, &todo));
                    todo.extend(docs.iter().rev().map(|d| (indent, flat, d)));
                }
                Doc::Trailing(t) => {
                    if self.line_is_over {
                        self.newline(indent);
                    }
                    self.out.push_str(if self.at_start { "" } else { "  " });
                    self.out.push_str(t);
                    self.line_is_over = true;
                }
                Doc::OwnLine(t) => {
                    if !self.at_start || self.line_is_over {
                        self.newline(indent);
                    }
                    self.out.push_str(t);
                    self.line_is_over = true;
                }
            }
        }
    }
}

// ---- from tokens to documents ----

/// Can this token be the end of a value (so that a `-` after it is a minus and not a sign)?
fn ends_value(kind: K) -> bool {
    use TokenKind::*;
    matches!(
        kind,
        NAME | INT | FLOAT | STRING | TRUE | FALSE | NONE | RPAREN | RBRACKET | QUESTION
    )
}

/// Decide which tokens of a logical line are written after a space, and give brackets their comments.
fn spaces(line: &mut [Tok]) {
    let (mut depth, mut sign_before) = (0, false);
    // The brackets that are open, and which of them are `a[...]`: there, `:` belongs to a slice.
    let mut index: Vec<bool> = Vec::new();
    for i in 0..line.len() {
        let kind = line[i].kind();
        let before = (i > 0).then(|| line[i - 1].kind());
        let after_value = before.is_some_and(ends_value);
        line[i].space = match before {
            None => false,
            _ if sign_before => false,
            Some(K::LPAREN | K::LBRACKET | K::DOT) => false,
            // `a[1:3]`
            Some(K::COLON) if index.last() == Some(&true) => false,
            // `f(x=1)`, but `x = 1`
            Some(K::ASSIGN) if depth > 0 => false,
            _ => match kind {
                // `a[:, 1]`
                K::COLON => before == Some(K::COMMA),
                K::COMMA | K::DOT | K::RPAREN | K::RBRACKET => false,
                K::LPAREN | K::LBRACKET => !after_value,
                K::ASSIGN => depth == 0,
                _ => true,
            },
        };
        // `@` in front of a line is a decorator, and otherwise a product.
        sign_before = matches!(kind, K::MINUS | K::TILDE | K::STAR | K::AT) && !after_value;
        if matches!(kind, K::LPAREN | K::LBRACKET | K::COMMA) && i + 1 < line.len() {
            let next = &mut line[i + 1].comments;
            if next.first().is_some_and(|c| !c.own_line) {
                line[i].beside = Some(next.remove(0).text);
            }
        }
        match kind {
            K::LPAREN | K::LBRACKET => {
                depth += 1;
                index.push(kind == K::LBRACKET && after_value);
            }
            K::RPAREN | K::RBRACKET => {
                depth -= 1;
                index.pop();
            }
            _ => {}
        }
    }
}

/// How loosely an operator binds; expressions break at the loosest one first. None: not a place to break.
fn looseness(kind: K) -> Option<u8> {
    use TokenKind::*;
    Some(match kind {
        PIPEGT => 0,
        IF | ELSE => 1,
        OR => 2,
        AND => 3,
        EQEQ | NOTEQ | LT | LE | GT | GE => 4,
        PIPE => 5,
        CARET => 6,
        AMP => 7,
        LSHIFT | RSHIFT => 8,
        PLUS | MINUS => 9,
        STAR | SLASH | SLASHSLASH | PERCENT | AT => 10,
        _ => return None,
    })
}

/// The index of the bracket that closes the one at `open`.
fn closing(line: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    for (i, t) in line.iter().enumerate().skip(open) {
        match t.kind() {
            K::LPAREN | K::LBRACKET => depth += 1,
            K::RPAREN | K::RBRACKET => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    line.len() - 1 // not reached: the lexer checked the brackets
}

/// The indices in `from..to` that are not inside a bracket opened there.
fn outside(line: &[Tok], from: usize, to: usize) -> Vec<usize> {
    let (mut out, mut i) = (Vec::new(), from);
    while i < to {
        out.push(i);
        if matches!(line[i].kind(), K::LPAREN | K::LBRACKET) {
            i = closing(line, i);
        }
        i += 1;
    }
    out
}

fn comments(tok: &Tok) -> impl Iterator<Item = Doc> {
    tok.comments.clone().into_iter().map(|c| {
        if c.own_line {
            Doc::OwnLine(c.text)
        } else {
            Doc::Trailing(c.text)
        }
    })
}

/// The comments around a comma go after it: those before it (`x  # why` and then the comma) too.
fn after_comma(tok: &Tok) -> impl Iterator<Item = Doc> {
    comments(tok).chain(tok.beside.clone().map(Doc::Trailing))
}

struct Builder<'t, 'a> {
    line: &'t [Tok<'a>],
    /// The line is a variant of an enum.
    in_enum: bool,
}

impl Builder<'_, '_> {
    /// The columns that `from..to` takes on one line.
    fn width(&self, from: usize, to: usize) -> usize {
        self.line[from..to]
            .iter()
            .map(|t| t.token.text.chars().count() + usize::from(t.space))
            .sum()
    }

    /// The tokens `from..to` in a row; only the brackets among them can break.
    fn row(&self, from: usize, to: usize, out: &mut Vec<Doc>) {
        let mut i = from;
        while i < to {
            let t = &self.line[i];
            // Those above an item are not part of its expression: `bracket` wrote them already.
            let before = i.checked_sub(1).map(|k| self.line[k].kind());
            if !matches!(before, Some(K::LPAREN | K::LBRACKET | K::COMMA)) {
                out.extend(comments(t));
            }
            let space = if t.space { " " } else { "" };
            if matches!(t.kind(), K::LPAREN | K::LBRACKET) {
                let close = closing(self.line, i);
                out.push(Doc::Text(space.to_string()));
                out.push(self.bracket(i, close));
                i = close;
            } else {
                out.push(Doc::Text(format!("{space}{}", t.token.text)));
            }
            i += 1;
        }
    }

    /// An expression inside a bracket: it can break before its loosest operators.
    fn expression(&self, from: usize, to: usize, out: &mut Vec<Doc>) {
        let outer = outside(self.line, from, to);
        let is_infix = |i: usize| i > from && ends_value(self.line[i - 1].kind());
        let operators = || {
            let found = outer.iter().filter(|i| is_infix(**i));
            found.filter_map(|i| Some((looseness(self.line[*i].kind())?, *i)))
        };
        let Some(loosest) = operators().map(|(l, _)| l).min() else {
            return self.row(from, to, out);
        };
        let (mut docs, mut start) = (Vec::new(), from);
        for (_, at) in operators().filter(|(l, _)| *l == loosest) {
            self.expression(start, at, &mut docs);
            docs.extend(comments(&self.line[at]));
            docs.push(Doc::Line);
            docs.push(Doc::Text(self.line[at].token.text.clone()));
            start = at + 1;
        }
        self.expression(start, to, &mut docs);
        out.push(group(docs, false));
    }

    /// `x`, `name=x` or `name: type`.
    fn item(&self, from: usize, to: usize, out: &mut Vec<Doc>) {
        let named = to > from + 2 && matches!(self.line[from + 1].kind(), K::ASSIGN | K::COLON);
        let value = if named { from + 2 } else { from };
        self.row(from, value, out);
        self.expression(value, to, out);
    }

    fn bracket(&self, open: usize, close: usize) -> Doc {
        let line = self.line;
        let after_value = open > 0 && ends_value(line[open - 1].kind());
        let is_square = line[open].kind() == K::LBRACKET;
        // Where the grammar takes a comma after the last item: calls, parameters, patterns, lists.
        let may_end_with_comma = after_value != is_square && !(self.in_enum && !is_square);
        let commas: Vec<usize> = outside(line, open + 1, close)
            .into_iter()
            .filter(|i| line[*i].kind() == K::COMMA)
            .collect();
        let ends_with_comma = close > open + 1 && line[close - 1].kind() == K::COMMA;
        // `d[1,]` is another index than `d[1]`.
        let one_part = is_square && after_value && ends_with_comma && commas.len() == 1;
        let has_comments = line[open].beside.is_some()
            || line[open + 1..=close]
                .iter()
                .any(|t| !t.comments.is_empty() || t.beside.is_some());
        // Breaking a short bracket such as `.mean(-1)` or `list[f64]` saves nothing and reads badly.
        let is_return_type = line[0].kind() == K::DEF && open > closing(line, 2);
        let small = if is_square && after_value { 40 } else { 8 };
        let short = self.width(open + 1, close) <= small || is_return_type;
        if !has_comments && (one_part || !ends_with_comma && short) {
            let text = |t: &Tok| format!("{}{}", if t.space { " " } else { "" }, t.token.text);
            let inside: String = line[open + 1..close].iter().map(text).collect();
            let (a, b) = (&line[open].token.text, &line[close].token.text);
            return Doc::Text(format!("{a}{inside}{b}"));
        }

        let mut docs = vec![Doc::Text(line[open].token.text.clone())];
        docs.extend(line[open].beside.clone().map(Doc::Trailing));
        let mut items = Vec::new();
        let mut start = open + 1;
        let last = if ends_with_comma { close - 1 } else { close };
        for end in commas.iter().copied().filter(|c| *c < last).chain([last]) {
            if start < end {
                items.extend(comments(&line[start]));
                self.item(start, end, &mut items);
            }
            if end == last {
                break;
            }
            items.push(Doc::Text(",".to_string()));
            items.extend(after_comma(&line[end]));
            items.push(Doc::Soft); // the next token brings its own space
            start = end + 1;
        }
        if one_part {
            items.push(Doc::Text(",".to_string()));
        } else if may_end_with_comma && start < last {
            items.push(Doc::IfBroken(","));
        }
        if ends_with_comma {
            items.extend(after_comma(&line[close - 1]));
        }
        items.extend(comments(&line[close]));
        if !items.is_empty() {
            docs.push(Doc::Indent(vec![Doc::Soft, group(items, ends_with_comma)]));
        }
        docs.push(Doc::Soft);
        docs.push(Doc::Text(line[close].token.text.clone()));
        group(docs, false)
    }
}

// ---- lines, indentation and blank lines ----

#[derive(Clone, Copy, PartialEq)]
enum What {
    Comment,
    Import,
    /// `@export`: belongs to the definition below it.
    Decorator,
    /// `def`, `struct`, `model`, `enum`
    Definition,
    /// `else`, `elif`, `except`: goes on with the statement above.
    Next,
    Other,
}

struct Entry {
    level: usize,
    blank_before: bool,
    what: What,
    /// A block follows.
    opens: bool,
    text: String,
}

fn layout(source: &Source, tokens: &[Token]) -> String {
    let mut entries: Vec<Entry> = Vec::new();
    // The indentation in the file of every open block, and whether it is the body of an enum.
    let mut blocks: Vec<(usize, bool)> = vec![(0, false)];
    let mut line: Vec<Tok> = Vec::new();
    let mut before: Vec<(usize, bool)> = blocks.clone(); // the open blocks of the line above
    let mut end = 0;
    for token in tokens {
        match token.kind {
            K::INDENT => {
                let is_enum = entries.last().is_some_and(|e| e.text.starts_with("enum "));
                blocks.push((token.span.end - token.span.start, is_enum));
                if let Some(e) = entries.last_mut() {
                    e.opens = true;
                }
            }
            K::DEDENT => {
                blocks.pop();
            }
            K::NEWLINE => {
                let level = blocks.len() - 1;
                spaces(&mut line);
                entries.push(statement(&mut line, level, blocks[level].1));
                before.clone_from(&blocks);
            }
            _ => {
                let (mut comments, blank_before) = gap(source, end, token.span.start);
                end = token.span.end;
                if line.is_empty() {
                    let next = blocks.len() - 1;
                    if comments.first().is_some_and(|c| !c.own_line)
                        && let Some(e) = entries.last_mut()
                    {
                        e.text.push_str("  ");
                        e.text.push_str(&comments.remove(0).text);
                    }
                    for c in comments.drain(..) {
                        // Where blocks end, a comment belongs to the deepest one it is indented like.
                        let inside = |level: &usize| before[*level].0 <= c.col;
                        let deepest = (next..before.len()).rev().find(inside);
                        entries.push(Entry {
                            level: deepest.unwrap_or(next),
                            blank_before: c.blank_before,
                            what: What::Comment,
                            opens: false,
                            text: c.text,
                        });
                    }
                }
                line.push(Tok {
                    token,
                    comments,
                    beside: None,
                    blank_before,
                    space: false,
                });
            }
        }
    }
    join(&entries)
}

/// One logical line, as text without its indentation.
fn statement(line: &mut Vec<Tok>, level: usize, in_enum: bool) -> Entry {
    let builder = Builder { line, in_enum };
    let mut docs = Vec::new();
    builder.row(0, line.len(), &mut docs);
    let indent = level * INDENT;
    let mut printer = Printer {
        out: String::new(),
        col: indent,
        at_start: true,
        line_is_over: false,
    };
    printer.print(&docs, indent);
    let what = match line[0].kind() {
        K::IMPORT | K::FROM => What::Import,
        K::DEF | K::STRUCT | K::MODEL | K::ENUM => What::Definition,
        K::AT => What::Decorator,
        K::ELSE | K::ELIF | K::EXCEPT => What::Next,
        _ => What::Other,
    };
    let entry = Entry {
        level,
        blank_before: line[0].blank_before,
        what,
        opens: false,
        text: printer.out,
    };
    line.clear();
    entry
}

/// How many empty lines go above entry `i`.
fn blank_lines(entries: &[Entry], i: usize) -> usize {
    let entry = &entries[i];
    let Some(above) = i.checked_sub(1).map(|k| &entries[k]) else {
        return 0;
    };
    let kept = usize::from(entry.blank_before);
    // The block just opened.
    if above.opens && entry.level > above.level {
        return 0;
    }
    // Comments directly above a definition belong to it.
    let attached = above.what == What::Comment && above.level == entry.level && kept == 0;
    let mut next = i;
    while entries[next].what == What::Comment
        && entries
            .get(next + 1)
            .is_some_and(|n| !n.blank_before && n.level == entry.level)
    {
        next += 1;
    }
    if matches!(entries[next].what, What::Definition | What::Decorator) {
        return match (attached || above.what == What::Decorator, entry.level) {
            (true, _) => 0,
            (false, 0) => 2,
            (false, _) => 1,
        };
    }
    // Comments between a block and its `else` belong to the statement, with or without empty lines.
    let rest = entries[i..].iter().take_while(|e| e.level == entry.level);
    let mut rest = rest.skip_while(|e| e.what == What::Comment);
    if rest.next().is_some_and(|e| e.what == What::Next) {
        return 0;
    }
    if entry.level == 0 && above.level > 0 {
        return 2;
    }
    if above.what == What::Import && entry.what != What::Import {
        return 1;
    }
    kept
}

fn join(entries: &[Entry]) -> String {
    let mut out = String::new();
    for (i, e) in entries.iter().enumerate() {
        out.extend(std::iter::repeat_n('\n', blank_lines(entries, i)));
        out.extend(std::iter::repeat_n(' ', e.level * INDENT));
        out.push_str(&e.text);
        out.push('\n');
    }
    out
}
