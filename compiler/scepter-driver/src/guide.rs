//! `scepter guide`: the manual, in the program itself, so that it is there without the internet and fits to this version.
//!
//! The pages are the ones in docs/, written in Markdown. Here they become plain text for a terminal: headings, lists, tables with columns,
//! code moved to the right.

use std::io::Write;

use crate::{EXIT_OK, EXIT_USAGE, explain};

/// Longer lines are hard to read, also in a wide window.
const WIDTH: usize = 100;

struct Topic {
    name: &'static str,
    /// Other words for it.
    also: &'static [&'static str],
    about: &'static str,
    text: &'static str,
}

macro_rules! topic {
    ($name:literal, $also:expr, $about:literal, $file:literal) => {
        Topic {
            name: $name,
            also: &$also,
            about: $about,
            text: include_str!(concat!("../../../docs/", $file)),
        }
    };
}

const PARTS: &[(&str, &[Topic])] = &[
    (
        "The language",
        &[
            topic!(
                "start",
                ["hello", "begin", "run", "first"],
                "the first program, the commands, what is different from Python",
                "guide/start.md"
            ),
            topic!(
                "basics",
                [
                    "types",
                    "variables",
                    "loops",
                    "if",
                    "for",
                    "while",
                    "numbers"
                ],
                "values, types, calculating, if, while, for",
                "guide/basics.md"
            ),
            topic!(
                "functions",
                ["def", "import", "main"],
                "functions, and programs with more than one file",
                "guide/functions.md"
            ),
            topic!(
                "data",
                [
                    "struct",
                    "structs",
                    "enum",
                    "enums",
                    "match",
                    "option",
                    "result",
                    "class",
                    "exceptions"
                ],
                "struct, enum and match, Option, Result",
                "guide/data.md"
            ),
            topic!(
                "collections",
                ["list", "lists", "dict", "dicts", "set", "sets"],
                "lists, dicts, sets",
                "guide/collections.md"
            ),
            topic!(
                "text",
                ["str", "string", "strings", "format"],
                "texts, and how to write numbers",
                "guide/text.md"
            ),
            topic!(
                "files",
                ["file", "input", "args", "arguments", "time", "random"],
                "files, the keyboard, arguments, clocks, random numbers",
                "guide/files.md"
            ),
            topic!(
                "with",
                ["close"],
                "closing what has to be closed",
                "language/with.md"
            ),
            topic!(
                "mistakes",
                ["mistake", "differences"],
                "typical mistakes, and what to write instead",
                "mistakes.md"
            ),
        ],
    ),
    (
        "Tensors and AI",
        &[
            topic!(
                "tensors",
                ["tensor", "shapes", "shape", "matmul"],
                "tables of numbers whose shapes the compiler checks",
                "tensors.md"
            ),
            topic!(
                "grad",
                ["gradient", "gradients", "value_and_grad"],
                "gradients",
                "grad.md"
            ),
            topic!(
                "orb",
                ["nn", "optim", "training", "train"],
                "networks, optimizers, saving",
                "orb/api.md"
            ),
            topic!(
                "llm",
                ["chat", "models", "gguf"],
                "language models",
                "llm/README.md"
            ),
            topic!("gpu", ["vulkan"], "graphics cards", "gpu.md"),
        ],
    ),
    (
        "Python",
        &[
            topic!(
                "python",
                [
                    "py", "try", "except", "pyerror", "attempt", "numpy", "torch"
                ],
                "libraries of Python in Scepter, and their exceptions",
                "python.md"
            ),
            topic!(
                "modules",
                ["module", "export"],
                "modules for Python, written in Scepter",
                "python-modules.md"
            ),
        ],
    ),
    (
        "Tests, speed, tools",
        &[
            topic!(
                "testing",
                ["test", "tests", "property_test", "generator"],
                "tests that look for mistakes by themselves",
                "testing.md"
            ),
            topic!(
                "speed",
                ["fast", "performance", "release", "benchmark"],
                "how a program gets fast",
                "guide/speed.md"
            ),
            topic!(
                "parallel",
                ["par", "threads", "thread"],
                "several threads with par for",
                "guide/parallel.md"
            ),
            topic!(
                "overflow",
                ["overflow-checks"],
                "whole numbers that do not fit",
                "overflow.md"
            ),
            topic!("vectors", ["simd", "vec"], "vec, by hand", "simd.md"),
            topic!(
                "tuning",
                ["tune", "kernels", "portable"],
                "kernels, and programs for other computers",
                "tuning.md"
            ),
            topic!(
                "editors",
                ["vscode", "editor", "lsp"],
                "VS Code, Neovim, Helix",
                "editors.md"
            ),
            topic!(
                "install",
                ["installing", "uninstall", "update"],
                "installing, updating, removing",
                "install.md"
            ),
            topic!(
                "troubleshooting",
                ["problem", "problems", "help"],
                "when something does not work",
                "troubleshooting.md"
            ),
        ],
    ),
];

fn topics() -> impl Iterator<Item = &'static Topic> {
    PARTS.iter().flat_map(|p| p.1)
}

fn list() -> String {
    let mut out = String::from("The manual of Scepter. It needs no internet.\n");
    for (part, all) in PARTS {
        out += &format!("\n{part}\n");
        for t in *all {
            out += &format!("  {:<17}{}\n", t.name, t.about);
        }
    }
    out += &format!(
        "\n  {:<17}{}\n",
        "errors E0401", "what an error means, the same as `scepter explain E0401`"
    );
    out + "\nscepter guide start      reads a page\nscepter guide sort       looks for a word on all pages\n"
}

/// All at once. Somebody who has read enough (`| more`, `| head`) may close the other end.
fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

pub fn run(args: &[String]) -> u8 {
    let words: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let is_error = |w: &String| w == "errors" || w == "error";
    match &words[..] {
        [] => say(&list()),
        [e] if is_error(e) => say(&format!(
            "An error has a number, and `scepter guide errors E0401` explains it:\n\n{}",
            explain::all()
        )),
        [e, code] if is_error(e) => return explain::run(std::slice::from_ref(code)),
        [word] => {
            if let Some(t) = topics().find(|t| t.name == word) {
                say(&plain(t.text, WIDTH));
            } else if is_code(word) {
                return explain::run(args);
            } else if let Some(t) = topics().find(|t| t.also.contains(&word.as_str())) {
                let text = plain(t.text, WIDTH);
                say(&format!("{text}\n(This is `scepter guide {}`.)\n", t.name));
            } else {
                return search(&args[0]);
            }
        }
        _ => return search(&args.join(" ")),
    }
    EXIT_OK
}

/// `E0401`
fn is_code(word: &str) -> bool {
    word.len() == 5 && word.starts_with('e') && word[1..].bytes().all(|b| b.is_ascii_digit())
}

/// Every page with this word, with the first lines that have it.
fn search(word: &str) -> u8 {
    let small = word.to_lowercase();
    let mut out = String::new();
    for t in topics() {
        let text = plain(t.text, 10_000);
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| l.to_lowercase().contains(&small))
            .collect();
        if lines.is_empty() {
            continue;
        }
        out += &format!("scepter guide {}  ({} times)\n", t.name, lines.len());
        for l in lines.iter().take(2) {
            out += &format!("    {}\n", around(l.trim(), &small, WIDTH - 4));
        }
    }
    if out.is_empty() {
        eprintln!(
            "error: nothing in the manual has `{word}` in it\n  = help: `scepter guide` lists all pages"
        );
        return EXIT_USAGE;
    }
    say(&out);
    EXIT_OK
}

/// A part of a long line, with the word in it.
fn around(line: &str, word: &str, width: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= width {
        return line.to_string();
    }
    let low = line.to_lowercase();
    let at = low.find(word).map_or(0, |i| low[..i].chars().count());
    let from = at.saturating_sub(width / 3).min(chars.len() - width);
    let part: String = chars[from..from + width].iter().collect();
    match from {
        0 => format!("{part}..."),
        _ => format!("...{}...", part.trim()),
    }
}

// ---- Markdown as plain text ----

/// `[text](address)` becomes `text`, with the address if it is on the internet; `**bold**` becomes `bold`.
fn inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(['[', '`', '*', '\\']) {
        out += &rest[..i];
        let from = &rest[i..];
        if let Some(code) = from.strip_prefix('`') {
            // Everything between the quotes stays as it is.
            let end = code.find('`').map_or(from.len(), |k| k + 2);
            out += &from[..end];
            rest = &from[end..];
        } else if let Some(after) = from.strip_prefix("**") {
            rest = after;
        } else if let Some((label, address, after)) = link(from) {
            out += &inline(label);
            if address.starts_with("http") && label != address {
                out += &format!(" ({address})");
            }
            rest = after;
        } else if let Some(after) = from.strip_prefix("\\|") {
            out.push('|');
            rest = after;
        } else {
            let one = from.chars().next().map_or(1, char::len_utf8);
            out += &from[..one];
            rest = &from[one..];
        }
    }
    out + rest
}

/// `[label](address)` at the start of the text, and what follows it.
fn link(text: &str) -> Option<(&str, &str, &str)> {
    let inner = text.strip_prefix('[')?;
    let end = inner.find("](")?;
    let label = &inner[..end];
    if label.contains('[') {
        return None;
    }
    let rest = &inner[end + 2..];
    let close = rest.find(')')?;
    Some((label, &rest[..close], &rest[close + 1..]))
}

fn wide(text: &str) -> usize {
    text.chars().count()
}

/// Lines of at most `width` letters; all but the first start with `indent`.
fn wrap(text: &str, first: &str, indent: &str, width: usize) -> String {
    let mut out = String::from(first);
    let mut at = wide(first);
    let mut empty = true;
    for word in text.split_whitespace() {
        if !empty && at + 1 + wide(word) > width {
            out += "\n";
            out += indent;
            at = wide(indent);
            empty = true;
        }
        if !empty {
            out.push(' ');
            at += 1;
        }
        out += word;
        at += wide(word);
        empty = false;
    }
    out + "\n"
}

/// The cells of a row of a table.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim().trim_start_matches('|');
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut all = vec![String::new()];
    let (mut code, mut escaped) = (false, false);
    for c in line.chars() {
        if c == '|' && !code && !escaped {
            all.push(String::new());
        } else if let Some(cell) = all.last_mut() {
            if c == '|' && escaped {
                cell.pop();
            }
            cell.push(c);
        }
        if c == '`' {
            code = !code;
        }
        escaped = c == '\\';
    }
    all.iter().map(|c| inline(c.trim())).collect()
}

fn table(lines: &[&str], width: usize) -> String {
    let is_rule = |l: &str| l.chars().all(|c| "|-: ".contains(c));
    let mut rows: Vec<Vec<String>> = Vec::new();
    for l in lines.iter().filter(|l| !is_rule(l)) {
        rows.push(cells(l));
    }
    // A head without words is only there because Markdown wants one.
    if rows.first().is_some_and(|r| r.iter().all(String::is_empty)) {
        rows.remove(0);
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut sizes = vec![0; columns];
    for r in &rows {
        for (k, c) in r.iter().enumerate() {
            sizes[k] = sizes[k].max(wide(c));
        }
    }
    // The columns share the room: what is short gets all it needs.
    let room = width.saturating_sub(2 + 2 * columns.saturating_sub(1));
    let mut left = room;
    let mut order: Vec<usize> = (0..columns).collect();
    order.sort_by_key(|k| sizes[*k]);
    for (done, k) in order.iter().enumerate() {
        let share = left / (columns - done);
        sizes[*k] = sizes[*k].min(share.max(8));
        left = left.saturating_sub(sizes[*k]);
    }
    let mut out = String::new();
    for r in &rows {
        let parts: Vec<Vec<String>> = r
            .iter()
            .zip(&sizes)
            .map(|(c, size)| wrap(c, "", "", *size).lines().map(str::to_string).collect())
            .collect();
        let height = parts.iter().map(Vec::len).max().unwrap_or(0);
        for h in 0..height {
            let mut line = String::from("  ");
            for (k, p) in parts.iter().enumerate() {
                let text = p.get(h).map_or("", String::as_str);
                line += text;
                if k + 1 < parts.len() {
                    line += &" ".repeat(sizes[k].saturating_sub(wide(text)) + 2);
                }
            }
            out += line.trim_end();
            out.push('\n');
        }
    }
    out
}

/// A page as text for a terminal.
fn plain(markdown: &str, width: usize) -> String {
    let mut out = String::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let start = line.trim_start();
        let depth = line.len() - start.len();
        if start.starts_with("```") {
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                out += format!("    {}", lines[i]).trim_end();
                out.push('\n');
                i += 1;
            }
            i += 1;
        } else if start.starts_with('|') {
            let end = (i..lines.len())
                .find(|k| !lines[*k].trim_start().starts_with('|'))
                .unwrap_or(lines.len());
            out += &table(&lines[i..end], width);
            i = end;
        } else if let Some(title) = start.strip_prefix('#') {
            let level = start.len() - title.trim_start_matches('#').len();
            let title = inline(title.trim_start_matches('#').trim());
            out += &title;
            out.push('\n');
            if level <= 2 {
                out += &if level == 1 { "=" } else { "-" }.repeat(wide(&title));
                out.push('\n');
            }
            i += 1;
        } else if start.is_empty() {
            if !out.is_empty() && !out.ends_with("\n\n") {
                out.push('\n');
            }
            i += 1;
        } else {
            // A paragraph, an item of a list or a quote: up to the next empty line or the next item.
            let digits = start.bytes().take_while(u8::is_ascii_digit).count();
            let mark = match start {
                s if s.starts_with("- ") || s.starts_with("* ") => 2,
                s if s.starts_with("> ") => 2,
                s if digits > 0 && s[digits..].starts_with(". ") => digits + 2,
                _ => 0,
            };
            let mut text = start[mark..].to_string();
            i += 1;
            while i < lines.len() {
                let next = lines[i].trim_start();
                let digits = next.bytes().take_while(u8::is_ascii_digit).count();
                let new = next.is_empty()
                    || ["- ", "* ", "|", "#", "```"]
                        .iter()
                        .any(|m| next.starts_with(m))
                    || digits > 0 && next[digits..].starts_with(". ");
                if new {
                    break;
                }
                text.push(' ');
                text += next.strip_prefix("> ").unwrap_or(next);
                i += 1;
            }
            let first = format!("{}{}", " ".repeat(depth), &start[..mark]);
            let indent = " ".repeat(depth + mark);
            out += &wrap(&inline(&text), &first, &indent, width);
        }
    }
    out.trim_end().to_string() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_becomes_text() {
        let text = "# A `b`\n\nSome **words** and a [link](x.md), a\n[site](https://a.b).\n\n- one\n  goes on\n- two `[1](2)`\n\n```sh\nrun | more\n```\n\n| | |\n| --- | --- |\n| `a \\| b` | c |\n| dd | [e](f.md) |\n\n## Next\n\n1. first\n2. second\n";
        let want = "A `b`\n=====\n\nSome words and a link, a site (https://a.b).\n\n- one goes on\n- two `[1](2)`\n\n    run | more\n\n  `a | b`  c\n  dd       e\n\nNext\n----\n\n1. first\n2. second\n";
        assert_eq!(plain(text, 80), want);
    }

    #[test]
    fn long_lines_are_broken() {
        assert_eq!(plain("- aaa bbb ccc ddd\n", 10), "- aaa bbb\n  ccc ddd\n");
        let t = plain(
            "| a | b |\n| --- | --- |\n| short | one two three four five six |\n",
            24,
        );
        assert!(t.lines().all(|l| wide(l) <= 24), "{t}");
        assert!(t.contains("  short  one two three"), "{t}");
    }

    #[test]
    fn every_page_is_readable() {
        let mut names = std::collections::HashSet::new();
        for t in topics() {
            for n in t.also.iter().chain([&t.name]) {
                assert!(names.insert(*n), "`{n}` leads to two pages");
            }
            let text = plain(t.text, WIDTH);
            assert!(text.lines().count() > 10, "{}", t.name);
            for l in text.lines() {
                // Code and long addresses stay as they are.
                let fixed = l.starts_with("    ") || l.contains("http") || l.contains('/');
                assert!(wide(l) <= WIDTH || fixed, "{}: {l}", t.name);
                assert!(
                    !l.contains("**") || fixed || l.contains('`'),
                    "{}: {l}",
                    t.name
                );
                assert!(
                    !l.contains("](") || l.contains('`') || fixed,
                    "{}: {l}",
                    t.name
                );
            }
            assert!(!text.contains("| --- |"), "{}", t.name);
        }
    }

    #[test]
    fn a_long_line_is_cut_around_the_word() {
        let line = "ä".repeat(90) + " word " + &"b".repeat(90);
        let part = around(&line, "word", 40);
        assert!(part.contains("word") && wide(&part) <= 46, "{part}");
    }
}
