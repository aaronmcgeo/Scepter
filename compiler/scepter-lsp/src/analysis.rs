//! The files an editor works on, and what the compiler knows about each of them.
//!
//! [`Workspace`] is where text comes from: an open document first, then the disk. [`Analysis`] is one run
//! of the front end for one file. It remembers which files it read, so it is used again until one of
//! them changes: typing in one file does not check the others again, except those that import it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::SystemTime;

use lsp_types::{Range, Uri};
use scepter_sema::{Checked, check_tolerant};
use scepter_syntax::ast::{Item, Module};
use scepter_syntax::beginners;
use scepter_syntax::diagnostics::Diagnostic;
use scepter_syntax::lexer::lex_tolerant;
use scepter_syntax::modules::{
    SourceMap, is_library, load_program, load_tolerant, missing, old_extension, shown_name,
};
use scepter_syntax::parser::parse_tolerant;
use scepter_syntax::source::{Source, Span};
use scepter_syntax::stdlib;
use scepter_syntax::tokens::{Token, TokenKind as K};

use crate::index::{self, Index, Program, Sym};
use crate::text::{self, key, library_name, normal};

/// The name of the program that an editor makes up around a module, to check the module inside it.
const AROUND: &str = "<editor>";

/// At most this many files are looked at in a workspace.
const MAX_FILES: usize = 5000;

#[derive(Clone)]
pub struct Doc {
    pub uri: Uri,
    pub path: String,
    pub version: i32,
    pub text: Rc<str>,
}

/// A file on disk as it was last read.
#[derive(Clone)]
struct OnDisk {
    changed: Option<SystemTime>,
    len: u64,
    text: Rc<str>,
}

#[derive(Clone, Default)]
pub struct Workspace {
    /// The open documents, by `text::key` of their path.
    pub docs: HashMap<String, Doc>,
    pub roots: Vec<String>,
    disk: RefCell<HashMap<String, OnDisk>>,
    /// Every `.scep` file below the roots, until a file comes or goes.
    files: RefCell<Option<Rc<Vec<String>>>>,
    analyses: RefCell<HashMap<String, Rc<Analysis>>>,
}

fn hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl Workspace {
    /// The text of a file as the editor sees it.
    pub fn read(&self, path: &str) -> Option<Rc<str>> {
        if let Some(doc) = self.docs.get(&key(path)) {
            return Some(doc.text.clone());
        }
        let about = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
        let changed = about.modified().ok();
        let mut disk = self.disk.borrow_mut();
        if let Some(old) = disk.get(&key(path))
            && old.changed == changed
            && old.len == about.len()
        {
            return Some(old.text.clone());
        }
        let text: Rc<str> = text::clean(&String::from_utf8(fs::read(path).ok()?).ok()?).into();
        let entry = OnDisk {
            changed,
            len: about.len(),
            text: text.clone(),
        };
        disk.insert(key(path), entry);
        Some(text)
    }

    /// A copy in which some files have another text: what would the compiler say then?
    pub fn trial(&self, texts: impl IntoIterator<Item = (String, String)>) -> Workspace {
        let mut copy = self.clone();
        for (path, new) in texts {
            let old = copy.docs.remove(&key(&path));
            let uri = old.map(|d| d.uri).or_else(|| text::uri_of(&path));
            let doc = uri.map(|uri| Doc {
                uri,
                path: path.clone(),
                version: 0,
                text: new.into(),
            });
            copy.docs.extend(doc.map(|d| (key(&path), d)));
        }
        copy
    }

    /// The editor is done with a document: the file on disk counts again.
    pub fn close(&mut self, path: &str) {
        self.docs.remove(&key(path));
        self.analyses.borrow_mut().remove(&key(path));
    }

    /// A file may have come or gone: look at the folders again when they are needed.
    pub fn files_changed(&mut self) {
        *self.files.borrow_mut() = None;
    }

    /// Every Scepter file of the workspace. Without a workspace: those next to the open documents.
    pub fn files(&self) -> Rc<Vec<String>> {
        if let Some(files) = &*self.files.borrow() {
            return files.clone();
        }
        let mut found = Vec::new();
        for root in &self.roots {
            collect(root, 12, &mut found);
        }
        if self.roots.is_empty() {
            for doc in self.docs.values() {
                if let Some((dir, _)) = doc.path.rsplit_once('/') {
                    collect(dir, 0, &mut found);
                }
            }
        }
        found.extend(self.docs.values().map(|d| d.path.clone()));
        found.sort_by_key(|p| key(p));
        found.dedup_by_key(|p| key(p));
        let found = Rc::new(found);
        *self.files.borrow_mut() = Some(found.clone());
        found
    }

    /// The analysis of a file, from the cache when nothing it read has changed.
    pub fn analysis(&self, path: &str) -> Option<Rc<Analysis>> {
        let old = self.analyses.borrow().get(&key(path)).cloned();
        let role = self.role(path)?;
        if let Some(old) = old
            && old.role == role
            && old.read.iter().all(|(file, was)| self.state(file) == *was)
        {
            return Some(old);
        }
        let new = Rc::new(Analysis::new(self, path, role)?);
        let mut all = self.analyses.borrow_mut();
        all.insert(key(path), new.clone());
        Some(new)
    }

    fn state(&self, path: &str) -> Option<u64> {
        self.read(path).map(|t| hash(&t))
    }

    /// Is the file a program, or a module of one? A file without `main` that another file imports is
    /// checked the way that file sees it; otherwise it would only be told that `main` is missing.
    fn role(&self, path: &str) -> Option<Role> {
        let text = self.read(path)?;
        if let Some(name) = library_name(path) {
            return Some(Role::Module {
                dir: path[..path.len() - name.len() - 1].to_string(),
                name: module_name(name),
            });
        }
        if text.lines().any(|l| l.starts_with("def main(")) {
            return Some(Role::Program);
        }
        for file in self.files().iter().filter(|f| key(f) != key(path)) {
            let Some((dir, _)) = file.rsplit_once('/') else {
                continue;
            };
            let inside = key(path).starts_with(&format!("{}/", key(dir)));
            if !inside || library_name(file).is_some() {
                continue;
            }
            let name = module_name(&path[dir.len() + 1..]);
            if self.read(file).is_some_and(|t| imports(&t, &name)) {
                let dir = dir.to_string();
                return Some(Role::Module { dir, name });
            }
        }
        Some(Role::Program)
    }
}

/// Does the text have a line `import name` or `from name import ...`?
fn imports(text: &str, name: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        matches!(words.next(), Some("import" | "from")) && words.next() == Some(name)
    })
}

pub fn module_name(file: &str) -> String {
    file.strip_suffix(".scep").unwrap_or(file).replace('/', ".")
}

fn is_source(name: &str) -> bool {
    name.ends_with(".scep")
}

fn collect(dir: &str, depth: usize, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{}/{name}", dir.trim_end_matches('/'));
        // Not through links: they could lead in circles.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let skip = name.starts_with('.') || name == "target" || name == "node_modules";
        if kind.is_dir() && depth > 0 && !skip {
            collect(&path, depth - 1, out);
        } else if kind.is_file() && is_source(&name) && out.len() < MAX_FILES {
            out.push(normal(&path));
        }
    }
}

/// Where the standard library can be opened in an editor: written out once per version.
pub fn library_dir() -> String {
    let name = format!("scepter-{}/stdlib", env!("CARGO_PKG_VERSION"));
    normal(&std::env::temp_dir().join(name).to_string_lossy())
}

/// Make sure that a file of the standard library is there, with the text the compiler uses.
fn write_library_file(path: &str) {
    let Some(name) = path.strip_prefix(&format!("{}/", library_dir())) else {
        return;
    };
    let Some(text) = stdlib::find(name) else {
        return;
    };
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return;
    }
    if let Some((dir, _)) = path.rsplit_once('/') {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(path, text); // without it, only "go to definition" into the library fails
}

#[derive(Clone, Debug, PartialEq)]
enum Role {
    Program,
    /// Imported as `name` by a program in `dir`.
    Module {
        dir: String,
        name: String,
    },
}

/// A diagnostic with the file it is about.
pub struct Problem {
    pub path: String,
    pub range: Range,
    pub what: Diagnostic,
    /// The help for people. `what` has that of the compiler, which the quick fixes read.
    pub help: String,
}

/// A place in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub path: String,
    pub range: Range,
}

pub struct Analysis {
    role: Role,
    /// Every file that was read, or looked for in vain, with a hash of its text.
    read: Vec<(String, Option<u64>)>,
    smap: SourceMap,
    /// The number of the analysed file in `smap`.
    root: usize,
    /// Where the files of the standard library are.
    library: String,
    pub checked: Checked,
    pub index: Index,
    /// Exactly what `scepter check` reports.
    pub problems: Vec<Problem>,
    /// The definitions of the file as they are written, and all of its tokens.
    pub outline: Vec<Item>,
    pub tokens: Vec<Token>,
}

impl Analysis {
    fn new(ws: &Workspace, path: &str, role: Role) -> Option<Analysis> {
        let text = ws.read(path)?;
        let read = RefCell::new(vec![(path.to_string(), Some(hash(&text)))]);
        // In a copy of the standard library, the modules are the files next to each other; everywhere
        // else they are the ones built into the compiler.
        let own_library = library_name(path).map(|n| path[..path.len() - n.len() - 1].to_string());
        let (main_name, main_text) = match &role {
            Role::Program => (path.to_string(), text.to_string()),
            Role::Module { dir, name } => {
                let program = format!("import {name}\n\n\ndef main():\n    pass\n");
                (format!("{dir}/{AROUND}"), program)
            }
        };
        let reader = |module: &[String]| -> Result<(String, String), String> {
            let shown = shown_name(module, &main_name);
            let file = match (&own_library, is_library(module)) {
                (Some(dir), true) => format!("{dir}/{shown}"),
                (None, true) => {
                    let found = stdlib::find(&shown).map(|t| (shown.clone(), t.to_string()));
                    return found.ok_or(shown);
                }
                _ => shown.clone(),
            };
            let look = |file: String| {
                let text = ws.read(&file);
                read.borrow_mut()
                    .push((file, text.as_ref().map(|t| hash(t))));
                text.map(|t| t.to_string())
            };
            if let Some(text) = look(file.clone()) {
                return Ok((shown, text));
            }
            Err(missing(shown, |_| {
                let old = file.strip_suffix(".scep").map(|stem| format!("{stem}.sct"));
                old.and_then(look).is_some()
            }))
        };
        let library = own_library.clone().unwrap_or_else(library_dir);

        // First what the compiler does. If a file does not even parse, a second look that skips what is
        // broken: it is where hover and the others get their answers from.
        let mut smap = SourceMap::new(Source::new(&main_name, &main_text));
        let (module, checked, found) = match load_program(&mut smap, &reader) {
            Ok(module) => {
                let (checked, found) = check_tolerant(&module);
                (module, checked, found)
            }
            Err(e) => {
                let found = located(&smap, &library, &e.diagnostics);
                let mut again = SourceMap::new(Source::new(&main_name, &main_text));
                let (module, _) = load_tolerant(&mut again, &reader);
                let checked = check_tolerant(&module).0;
                return Some(Self::finish(
                    role,
                    read.into_inner(),
                    again,
                    library,
                    &module,
                    checked,
                    found,
                ));
            }
        };
        let found = located(&smap, &library, &found);
        let read = read.into_inner();
        Some(Self::finish(
            role, read, smap, library, &module, checked, found,
        ))
    }

    fn finish(
        role: Role,
        read: Vec<(String, Option<u64>)>,
        smap: SourceMap,
        library: String,
        module: &Module,
        checked: Checked,
        mut problems: Vec<Problem>,
    ) -> Analysis {
        if let Some(d) = old_extension(&smap.main().name) {
            problems.extend(located(&smap, &library, &[d]));
        }
        let main_dir = smap.main().name.rsplit_once('/').map_or("", |(d, _)| d);
        let is_module = |name: &str| match &role {
            Role::Module { name: wanted, .. } => module_name(name) == *wanted,
            Role::Program => false,
        };
        let within = |name: &str| {
            let inside = name.strip_prefix(main_dir).unwrap_or(name);
            inside.trim_start_matches('/').to_string()
        };
        let root = smap
            .files
            .iter()
            .position(|(_, s)| is_module(&within(&s.name)))
            .unwrap_or(0);
        let modules: Vec<(String, Span)> = smap
            .files
            .iter()
            .skip(1)
            .map(|(base, s)| {
                let start = Span {
                    line: 1,
                    col: 1,
                    start: *base,
                    end: *base,
                };
                (module_name(&within(&s.name)), start)
            })
            .collect();
        let (base, source) = &smap.files[root];
        let mut tokens = lex_tolerant(source).0;
        for t in &mut tokens {
            t.span.start += base;
            t.span.end += base;
        }
        let outline = parse_tolerant(tokens.clone(), 0).0.items;
        let structure = |k| matches!(k, K::NEWLINE | K::INDENT | K::DEDENT | K::EOF);
        let words: Vec<Token> = tokens
            .iter()
            .filter(|t| !structure(t.kind))
            .cloned()
            .collect();
        let index = index::build(&Program {
            module,
            checked: &checked,
            tokens: &words,
            imports: &outline,
            root: (*base, base + source.len()),
            modules: &modules,
        });
        Analysis {
            role,
            read,
            root,
            library,
            checked,
            index,
            problems,
            outline,
            tokens,
            smap,
        }
    }

    /// The analysed file.
    pub fn source(&self) -> &Source {
        &self.smap.files[self.root].1
    }

    /// An offset in the program, from one in the analysed file.
    pub fn global(&self, offset: usize) -> usize {
        self.smap.files[self.root].0 + offset
    }

    pub fn path(&self) -> &str {
        &self.read[0].0
    }

    /// A span of the program as a span of the analysed file.
    pub fn local(&self, span: Span) -> Span {
        local(span, self.smap.files[self.root].0)
    }

    /// Did the analysis read this file?
    pub fn reads(&self, path: &str) -> bool {
        self.read.iter().any(|(p, _)| key(p) == key(path))
    }

    /// What the names of this file start with: nothing in a program, `geometry.` in a module.
    pub fn prefix(&self) -> String {
        match &self.role {
            Role::Program => String::new(),
            Role::Module { name, .. } => format!("{name}."),
        }
    }

    /// Every indented block: where it starts and ends (as offsets in the program), and its indentation.
    pub fn blocks(&self) -> Vec<(usize, usize, usize)> {
        let mut open = Vec::new();
        let mut out = Vec::new();
        for t in &self.tokens {
            match t.kind {
                K::INDENT => {
                    open.push(out.len());
                    out.push((t.span.start, usize::MAX, t.span.end - t.span.start));
                }
                K::DEDENT => {
                    if let Some(at) = open.pop() {
                        out[at].1 = t.span.end;
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The range of a span in the analysed file.
    pub fn range(&self, span: Span) -> Range {
        text::range(self.source(), self.local(span))
    }

    /// Where a symbol is defined. None: it is built in.
    pub fn site(&self, sym: &Sym) -> Option<Site> {
        let def = self.index.defs.get(sym)?;
        Some(place(&self.smap, &self.library, def.span))
    }

    /// The `##` lines directly above a definition; for a module, the comment its file starts with.
    pub fn doc(&self, sym: &Sym) -> String {
        let Some(def) = self.index.defs.get(sym) else {
            return String::new();
        };
        let source = self.smap.for_span(def.span);
        let line = |n: usize| source.line_text(n).trim().to_string();
        let mut lines = Vec::new();
        if matches!(sym, Sym::Module(_)) {
            let all = (1..=source.line_count()).map(line);
            lines.extend(all.take_while(|l| l.starts_with('#')));
        } else {
            let above = (1..def.span.line).rev().map(line);
            lines.extend(above.take_while(|l| l.starts_with("##")));
            lines.reverse();
        }
        let text = |l: &String| l.trim_start_matches('#').trim().to_string();
        lines.iter().map(text).collect::<Vec<_>>().join("\n")
    }

    /// The end of the definition that starts at an offset, with the block below it.
    pub fn end_of(&self, start: usize) -> usize {
        // The DEDENT that closes the block above starts at the same place.
        let is_word = |t: &Token| t.span.start >= start && !t.text.is_empty();
        let at = self.tokens.iter().position(is_word).unwrap_or(0);
        let (mut depth, mut end) = (0, start);
        for (i, t) in self.tokens.iter().enumerate().skip(at) {
            match t.kind {
                K::INDENT => depth += 1,
                K::DEDENT if depth <= 1 => break,
                K::DEDENT => depth -= 1,
                K::NEWLINE => {
                    let opens = self.tokens.get(i + 1).is_some_and(|n| n.kind == K::INDENT);
                    if depth == 0 && !opens {
                        break;
                    }
                }
                _ => end = t.span.end,
            }
        }
        end
    }
}

fn local(span: Span, base: usize) -> Span {
    Span {
        start: span.start.saturating_sub(base),
        end: span.end.saturating_sub(base),
        ..span
    }
}

/// The file and range of a span of the program.
fn place(smap: &SourceMap, library: &str, span: Span) -> Site {
    let files = smap.files.iter().rev();
    let (base, source) = files
        .clone()
        .find(|(base, _)| *base <= span.start)
        .unwrap_or(&smap.files[0]);
    let known = stdlib::find(&source.name).is_some();
    let path = if known {
        format!("{library}/{}", source.name)
    } else {
        source.name.clone()
    };
    write_library_file(&path);
    Site {
        path,
        range: text::range(source, local(span, *base)),
    }
}

fn located(smap: &SourceMap, library: &str, found: &[Diagnostic]) -> Vec<Problem> {
    let problem = |d: &Diagnostic| {
        let at = place(smap, library, d.span);
        Problem {
            path: at.path,
            range: at.range,
            what: d.clone(),
            help: beginners::improve(d, smap.for_span(d.span)).help,
        }
    };
    found.iter().map(problem).collect()
}
