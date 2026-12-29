//! Better help for what people write who come from Python or another language.
//!
//! The lexer, the parser and the checker say what is wrong. What somebody *meant* can only be guessed from the words around the
//! error, and that guess is made here, in one place, when an error is shown. docs/mistakes.md has an example of every one, and
//! tools/ux_test.py checks that each says what is written there, and that the corrected program compiles.

use crate::diagnostics::Diagnostic;
use crate::modules::SourceMap;
use crate::source::Source;

/// The diagnostics as they are shown, for a program of several files.
pub fn improve_all(diags: &[Diagnostic], smap: &SourceMap) -> Vec<Diagnostic> {
    let better = |d: &Diagnostic| improve(d, smap.for_span(d.span));
    diags.iter().map(better).collect()
}

/// The same error, with help that fits what was probably meant. SCEPTER_GUESS=0 leaves it as the checker made it: the tests that
/// compare the compiler with the prototype, letter by letter, need that.
pub fn improve(d: &Diagnostic, source: &Source) -> Diagnostic {
    if std::env::var("SCEPTER_GUESS").is_ok_and(|v| v == "0") {
        return d.clone();
    }
    let line: Vec<char> = source.line_text(d.span.line).chars().collect();
    let from = d.span.col.saturating_sub(1).min(line.len());
    let to = (from + d.span.end.saturating_sub(d.span.start)).min(line.len());
    let text = |part: &[char]| part.iter().collect::<String>();
    let place = Place {
        line: text(&line).trim().to_string(),
        before: text(&line[..from]),
        word: text(&line[from..to]),
        after: text(&line[to..]),
    };
    match help(d, &place) {
        Some(help) => Diagnostic { help, ..d.clone() },
        None => d.clone(),
    }
}

/// The line of an error, cut at the underlined part.
struct Place {
    line: String,
    before: String,
    word: String,
    after: String,
}

const NUMPY: &str = "Scepter has tensors of its own: `import orb` (docs/orb)";

/// Modules of Python that programs begin with. What Scepter has itself is not here.
pub const OF_PYTHON: [&str; 46] = [
    "PIL",
    "argparse",
    "asyncio",
    "bs4",
    "collections",
    "csv",
    "cv2",
    "dataclasses",
    "datetime",
    "decimal",
    "flask",
    "functools",
    "glob",
    "hashlib",
    "http",
    "itertools",
    "jax",
    "json",
    "logging",
    "matplotlib",
    "numpy",
    "openai",
    "pandas",
    "pickle",
    "plotly",
    "pygame",
    "re",
    "requests",
    "scipy",
    "seaborn",
    "shutil",
    "sklearn",
    "socket",
    "sqlite3",
    "statistics",
    "subprocess",
    "sympy",
    "tensorflow",
    "threading",
    "tkinter",
    "tokenizers",
    "torch",
    "tqdm",
    "transformers",
    "urllib",
    "uuid",
];

/// The same import, from Python: `import a.b as c` is `from python.a import b as c`.
fn from_python(line: &str) -> String {
    let line = line.split('#').next().unwrap_or("").trim();
    let fixed = match line.strip_prefix("import ") {
        Some(rest) => {
            let (path, other) = rest.split_once(" as ").unwrap_or((rest, ""));
            let (path, other) = (path.trim(), other.trim());
            let (folder, name) = path
                .rsplit_once('.')
                .map_or((String::new(), path), |(f, n)| (format!(".{f}"), n));
            let other = if other.is_empty() || other == name {
                String::new()
            } else {
                format!(" as {other}")
            };
            format!("from python{folder} import {name}{other}")
        }
        None => line.replacen("from ", "from python.", 1),
    };
    let module = fixed
        .trim_start_matches("from python")
        .trim_start_matches('.')
        .trim_start_matches(" import ");
    let orb = ["numpy", "torch", "tensorflow", "jax"]
        .iter()
        .any(|m| module.starts_with(m));
    let more = if orb {
        "; for tensors of Scepter: `import orb`"
    } else {
        ""
    };
    format!("it is a module of Python: `{fixed}`{more}")
}

fn help(d: &Diagnostic, p: &Place) -> Option<String> {
    let fixed = match d.code {
        "E0106" => character(p),
        "E0107" if p.word == "{" && is_value(p) => collection(p),
        "E0107" if p.word == "{" => BRACES,
        "E0108" => return reserved(p),
        "E0201" => return syntax(d, p),
        "E0203" => "all lines of a block start in the same column: use four spaces for each step",
        "E0304" if p.line.contains("__name__") => "remove these lines: `main` is started by itself",
        "E0304" if p.line.trim() == "main()" => "remove this line: `main` is started by itself",
        "E0209" if p.word == "{" => collection(p),
        "E0301" => return name(d, p),
        "E0303" => match p.word.as_str() {
            "string" | "String" => "the type of a text is `str`",
            "integer" | "long" => "whole numbers are `i64`",
            "double" | "number" => "numbers with decimals are `f64`",
            "boolean" => "the type of `True` and `False` is `bool`",
            "list" => "say what is in it, for example `list[i64]`",
            "dict" => "say what is in it, for example `dict[str, i64]`",
            _ => "",
        },
        "E0306" => return module(d, p),
        "E0401" => return types(d, p),
        "E0402" if p.word.starts_with("end") && d.title.contains("`print`") => {
            "`write(\"a\")` prints without a new line: `from std.io import write`"
        }
        "E0402" if p.word.starts_with("sep") && d.title.contains("`print`") => {
            "`join([\"a\", \"b\"], \"-\")` puts texts together: `from std.string import join`"
        }
        "E0404" => return member(d, p),
        "E0407" if d.title.starts_with("cannot index a value of type str") => {
            "`slice(s, 0, 1)` is the first character: `from std.string import slice`"
        }
        "E0407" if d.title.starts_with("`+` is not defined for list") => {
            "`xs.extend(ys)` adds the items of another list"
        }
        _ => "",
    };
    (!fixed.is_empty()).then(|| fixed.to_string())
}

const DICT: &str = "an empty dict is `d: dict[str, i64] = dict()`, and `d[\"a\"] = 1` adds to it";
const SET: &str = "an empty set is `s: set[i64] = set()`, and `s.add(1)` adds to it";

/// Does the `{` begin a value, and not a block?
fn is_value(p: &Place) -> bool {
    p.before.trim_end().ends_with(['=', '(', ',', '['])
}

fn collection(p: &Place) -> &'static str {
    let inside = p.after.split('}').next().unwrap_or("").trim();
    if inside.is_empty() || inside.contains(':') {
        DICT
    } else {
        SET
    }
}

const BRACES: &str = "a block starts with `:`, and its lines are indented, without `{ }`";

fn character(p: &Place) -> &'static str {
    match p.word.chars().next() {
        Some('\'') => "texts have double quotes: `\"hi\"`",
        Some('!') => "write `not x`",
        Some('?') => "write `a if condition else b`",
        Some(';') => "a line ends by itself, without `;`",
        Some('\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{2018}' | '\u{2019}') => {
            "these are the quotes of a word processor; code needs plain ones: `\"`"
        }
        Some('\u{a0}') => {
            "this is a special blank, probably copied from a website: type a normal one"
        }
        _ => "",
    }
}

/// The last name in a text: `import numpy as` gives `numpy` when `as` is cut off.
fn last_name(text: &str) -> &str {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let text = text.trim_end();
    &text[text.rfind(|c| !part(c)).map_or(0, |i| {
        i + text[i..].chars().next().map_or(1, char::len_utf8)
    })..]
}

fn reserved(p: &Place) -> Option<String> {
    let after = p.after.trim_start();
    // Used as a name: then another name is what is needed, as the lexer says.
    if (after.starts_with('=') && !after.starts_with("==")) || after.starts_with([',', ')', '.']) {
        return None;
    }
    let fixed = match p.word.as_str() {
        "class" => "use `struct`: it has fields and methods",
        "raise" => {
            "there are no exceptions: what can fail returns a `Result`, and `match` looks at it"
        }
        "lambda" | "fn" => "functions are written with `def`, at the top level",
        "global" => "give the value to the function, and return the new one",
        "del" => "memory is freed by itself; a list has `xs.pop()` and `xs.remove(v)`",
        "is" if after.starts_with("not ") => "write `!=`",
        "is" => "write `==`",
        "assert" => "write `if`, and end the program with `exit(1)`: `from std.env import exit`",
        "let" | "var" | "const" | "mut" => "leave it out: `x = 1`",
        "yield" => "collect the values in a list, and return that",
        "async" | "await" => "`par for` runs a loop on all cores",
        "impl" | "trait" => "methods are written inside of the `struct`",
        "as" => {
            let name = last_name(&p.before);
            if p.line.starts_with("import ") {
                return Some(match name.split('.').next().unwrap_or("") {
                    "std" | "orb" => format!("write `import {name}`, and use the whole name"),
                    _ => from_python(&p.line),
                });
            }
            if p.line.contains("open(") {
                FILES
            } else {
                "another name for something is not possible: use its own"
            }
        }
        _ => return None,
    };
    Some(fixed.to_string())
}

const FILES: &str = "`read_text(\"a.txt\")` reads a whole file: `from std.fs import read_text`";

fn syntax(d: &Diagnostic, p: &Place) -> Option<String> {
    let found = d.label.strip_prefix("found ").unwrap_or("");
    let first = p.line.split_whitespace().next().unwrap_or("");
    let variable = |sign: &str| {
        let name = last_name(p.line.trim_end_matches(sign)).to_string();
        (!name.is_empty()).then_some(name)
    };
    if d.title == "expected `:`" {
        if found == "`if`" && p.before.trim() == "else" {
            return Some("write `elif`".to_string());
        }
        return match found {
            "end of line" => Some(format!("the line of `{first}` ends with `:`")),
            "`=`" => Some("compare with `==`".to_string()),
            "`{`" => Some(BRACES.to_string()),
            "`|`" if first == "case" => Some("write a `case` for each of them".to_string()),
            _ => None,
        };
    }
    if d.title.starts_with("expected `:` and a type") {
        let name = last_name(&p.before);
        return (!name.is_empty()).then(|| format!("for example `{name}: i64`"));
    }
    if p.line.ends_with("++") {
        return variable("+").map(|v| format!("write `{v} += 1`"));
    }
    if p.line.ends_with("--") {
        return variable("-").map(|v| format!("write `{v} -= 1`"));
    }
    if first == "print" && p.before.trim() == "print" {
        return Some("write the brackets: `print(\"hi\")`".to_string());
    }
    // `f"..."`: the name is the last thing before the text.
    if found.starts_with("`\"") && p.before.ends_with('f') && !p.before.ends_with("if") {
        return Some("put the parts together: `\"b is \" + str(b)`".to_string());
    }
    let own = |c: &str| found == format!("`{c}`");
    let written = |sign: &str| p.before.ends_with(sign) || p.after.starts_with(sign);
    let fixed = if own("&") && written("&") {
        "write `and`"
    } else if own("|") && written("|") {
        "write `or`"
    } else if own("+") && p.before.ends_with('=') {
        "write `+=`"
    } else if own("for") && p.before.contains('[') {
        "start with an empty list, and `append` in a loop"
    } else if own(",") && first == "for" {
        "a loop has one variable: `for i in range(len(xs)):`, and then `x = xs[i]`"
    } else if first == "switch" || first == "case" {
        "write `match x:` with `case 1:` below it"
    } else if own("?") {
        "write `a if condition else b`"
    } else if own(",") && ends_in_digit(&p.before) && starts_with_digit(&p.after) {
        "numbers have no comma inside: `1000` or `1_000`"
    } else if [
        "int", "float", "string", "str", "bool", "auto", "double", "i64", "f64",
    ]
    .contains(&first)
        && p.before.trim() == first
    {
        return Some(format!("leave the type out: `{} = ...`", p.word));
    } else {
        return None;
    };
    Some(fixed.to_string())
}

fn ends_in_digit(text: &str) -> bool {
    text.ends_with(|c: char| c.is_ascii_digit())
}

fn starts_with_digit(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
}

/// Functions of Python that are somewhere else here.
fn name(d: &Diagnostic, p: &Place) -> Option<String> {
    // `sums = 0` and then `print(sum)` is a slip of the finger, `sum(xs)` is not.
    if !d.help.is_empty() && !p.after.starts_with(['(', '.']) {
        return None;
    }
    let std = |module: &str, what: &str| {
        Some(format!(
            "`{what}` is in the standard library: `from std.{module} import {what}`"
        ))
    };
    let fixed = match p.word.as_str() {
        "input" => "`read_line()` waits for a line: `from std.io import read_line`",
        "open" => FILES,
        "true" => "write `True`",
        "false" => "write `False`",
        "null" | "nil" | "none" | "NULL" => NOTHING,
        "print_" | "println" | "printf" | "echo" | "puts" => "write `print(...)`",
        "sum" => "add in a loop: `total += x`",
        "sorted" => "`xs.sort()` sorts a list",
        "enumerate" | "zip" => "count: `for i in range(len(xs)):`, and then `x = xs[i]`",
        "np" | "numpy" | "torch" => NUMPY,
        "sys" => "`args` and `exit` are in `std.env`: `from std.env import args`",
        "random" => RANDOM,
        "time" => "for example `from std.time import stopwatch`",
        "math" => "for example `from std.math import sin`; `sqrt` is there without an import",
        "__name__" => "remove these lines: the program is started by itself",
        "exit" | "quit" => return std("env", "exit"),
        "round" | "floor" | "ceil" | "sin" | "cos" | "tan" | "exp" | "log" | "pow" => {
            return std("math", &p.word);
        }
        "hex" | "bin" => return std("fmt", &p.word),
        _ => return None,
    };
    Some(fixed.to_string())
}

const NOTHING: &str = "a value that can be missing is an `Option`: `x: Option[i64] = Nothing`";
const RANDOM: &str = "`rng(1).between(1, 6)` is a random number: `from std.random import rng`";

fn module(d: &Diagnostic, p: &Place) -> Option<String> {
    let module = d.title.strip_prefix("module `")?.split(['`', '.']).next()?;
    let fixed = match module {
        "random" => RANDOM,
        m if OF_PYTHON.contains(&m) => return Some(from_python(&p.line)),
        "sys" => "`args` and `exit` are in `std.env`: `from std.env import args`",
        "os" | "io" | "pathlib" => "files are in `std.fs`: `from std.fs import read_text`",
        "math" | "string" | "time" | "env" | "fs" | "fmt" => {
            return Some(format!("write `import std.{module}`"));
        }
        _ => return None,
    };
    Some(fixed.to_string())
}

fn types(d: &Diagnostic, p: &Place) -> Option<String> {
    if p.word == "None" {
        return Some(NOTHING.to_string());
    }
    let after = p.before.trim_end();
    let left = after.strip_suffix('%').map(str::trim_end);
    if left.is_some_and(|l| l.ends_with('"')) {
        return Some("put the parts together: `\"n = \" + str(n)`".to_string());
    }
    if after.ends_with('*') && d.label.starts_with("expected str") {
        return Some("`repeat(s, 3)`: `from std.string import repeat`".to_string());
    }
    if d.title.starts_with("cannot convert a str") {
        let what = if d.title.contains("to f") {
            "to_float"
        } else {
            "to_int"
        };
        return Some(format!(
            "`{what}(s)` is a `Result`, because the text may be no number: `from std.string import {what}`"
        ));
    }
    let (expected, found) = d.label.strip_prefix("expected ")?.split_once(", found ")?;
    if expected.starts_with(['i', 'u']) && found.starts_with('f') && !d.help.is_empty() {
        return Some(format!(
            "`{found}(...)` around the whole number keeps the decimals, `{expected}(...)` around this one drops them"
        ));
    }
    if !d.help.is_empty() {
        return None;
    }
    // `x = "a"`, after `x = 1`. Without the blanks it is the field of a struct: `Point(x="a")`.
    let rest = p.after.trim_start();
    let whole = rest.is_empty() || rest.starts_with('#');
    if let Some(left) = p.before.strip_suffix(" = ").map(str::trim)
        && whole
        && !left.is_empty()
        && last_name(left) == left
        && !left.contains('.')
    {
        return Some(format!(
            "`{left}` keeps the type of its first value: use another name"
        ));
    }
    let open = p.before.matches('[').count() > p.before.matches(']').count();
    (open && after.ends_with(',')).then(|| "all items of a list have the same type".to_string())
}

fn member(d: &Diagnostic, p: &Place) -> Option<String> {
    if !d.help.is_empty() {
        return None;
    }
    let (_, of) = d.title.split_once("a value of type ")?;
    let of = of.split(" has no ").next()?;
    let (list, text) = (of.starts_with("list["), of == "str");
    let fixed = match p.word.as_str() {
        "length" | "size" | "len" | "Length" if list || text => "write `len(x)`",
        "push" | "add" | "push_back" | "Add" if list => "write `.append(x)`",
        "count" if list => "count in a loop: `if x == 3:`, and then `n += 1`",
        "format" if text => "put the parts together: `\"n = \" + str(n)`",
        "startswith" if text => "`starts_with(s, \"a\")`: `from std.string import starts_with`",
        "endswith" if text => "`ends_with(s, \"a\")`: `from std.string import ends_with`",
        "join" if text => "`join(xs, \", \")`: `from std.string import join`",
        "split" if text => {
            "`split(s, \",\")`, or `split_whitespace(s)`: `from std.string import split`"
        }
        name @ ("count" | "upper" | "lower" | "strip" | "lstrip" | "rstrip" | "replace"
        | "find")
            if text =>
        {
            return Some(format!(
                "`{name}` is a function: `from std.string import {name}`"
            ));
        }
        _ => return None,
    };
    Some(fixed.to_string())
}
