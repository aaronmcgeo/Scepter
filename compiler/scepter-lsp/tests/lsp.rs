//! The language server through its front door: every test starts `scepter-lsp` and sends it what an
//! editor would send.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{Editor, find, repo};
use scepter_syntax::beginners::improve_all;
use scepter_syntax::modules::{SourceMap, load_program, shown_name};
use scepter_syntax::source::Source;
use scepter_syntax::stdlib;
use serde_json::{Value, json};

const GEO: &str = "\
## A point in the plane.
struct Point:
    x: f64
    y: f64

    ## How far it is from the origin.
    def length(self) -> f64:
        return sqrt(self.x * self.x + self.y * self.y)


enum Shape:
    Circle(f64)
    Empty


## Twice as much.
def double(v: f64) -> f64:
    return v * 2.0
";

const MAIN: &str = "\
import geo
from geo import Point, double

LIMIT: i64 = 3


def area(s: geo.Shape) -> f64:
    match s:
        case Circle(r):
            return r * r * 3.0
        case Empty:
            return 0.0


def main():
    p = Point(x=1.0, y=2.0)
    total = 0.0
    for i in range(LIMIT):
        total += double(p.length())
    print(total, area(geo.Shape.Circle(1.0)))
";

fn geometry(name: &str) -> Editor {
    let mut e = Editor::new(name, &[("geo.scep", GEO), ("main.scep", MAIN)]);
    e.open("main.scep", MAIN);
    e
}

// ---- diagnostics ----

#[test]
fn diagnostics_follow_the_typing() {
    let mut e = Editor::new("typing", &[]);
    e.open("a.scep", "def main():\n    x = 1\n    print(y)\n");
    let found = e.diagnostics("a.scep");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["code"], "E0301");
    assert_eq!(
        found[0]["range"]["start"],
        json!({ "line": 2, "character": 10 })
    );
    assert_eq!(
        found[0]["range"]["end"],
        json!({ "line": 2, "character": 11 })
    );
    let message = found[0]["message"].as_str().unwrap();
    assert!(
        message.starts_with("cannot find `y`: not defined"),
        "{message}"
    );

    let y =
        json!({ "start": { "line": 2, "character": 10 }, "end": { "line": 2, "character": 11 } });
    e.change("a.scep", 2, json!([{ "range": y, "text": "x" }]));
    assert_eq!(e.diagnostics("a.scep"), Vec::<Value>::new());
}

#[test]
fn many_quick_edits_give_one_answer() {
    let mut e = Editor::new("quick", &[]);
    e.open("a.scep", "def main():\n    pass\n");
    assert!(e.diagnostics("a.scep").is_empty());
    let started = Instant::now();
    for i in 0..20 {
        let text = format!("def main():\n    print(nope{i})\n");
        e.change("a.scep", i + 2, json!([{ "text": text }]));
    }
    let found = e.diagnostics("a.scep");
    let message = found[0]["message"].as_str().unwrap();
    assert!(
        message.contains("nope19"),
        "the first answer is about the last text: {message}"
    );
    assert!(
        started.elapsed() >= Duration::from_millis(200),
        "it waits for a pause"
    );
}

#[test]
fn an_error_in_a_module_is_shown_there_and_goes_away() {
    let bad = GEO.replace("v * 2.0", "v * oops");
    let mut e = Editor::new("modules", &[("geo.scep", &bad), ("main.scep", MAIN)]);
    e.open("main.scep", MAIN);
    assert!(e.diagnostics("main.scep").is_empty());
    let found = e.diagnostics("geo.scep");
    assert_eq!((found.len(), &found[0]["code"]), (1, &json!("E0301")));
    // Open the module: it is checked as a module, so nobody asks it for a `main`.
    e.open("geo.scep", GEO);
    assert!(e.diagnostics("geo.scep").is_empty());
    // An edit in the module reaches the file that imports it.
    let renamed = GEO.replace("def double", "def triple");
    e.change("geo.scep", 2, json!([{ "text": renamed }]));
    assert_eq!(e.diagnostics("main.scep")[0]["code"], "E0308");
}

#[test]
fn a_module_with_the_old_extension_is_not_found_but_named() {
    let mut e = Editor::new("old", &[("geo.sct", GEO), ("main.scep", MAIN)]);
    e.open("main.scep", MAIN);
    let found = e.diagnostics("main.scep");
    assert_eq!(found[0]["code"], "E0306");
    let text = found[0].to_string();
    assert!(
        text.contains("geo.sct") && text.contains("scepter migrate"),
        "{text}"
    );
    // Somebody opens the old file itself: the same error as from `scepter check`.
    e.open("geo.sct", MAIN);
    let found = format!("{:?}", e.diagnostics("geo.sct"));
    assert!(found.contains("E0309"), "{found}");
}

#[test]
fn a_second_definition_points_to_the_first() {
    let mut e = Editor::new("twice", &[]);
    e.open(
        "a.scep",
        "def f():\n    pass\n\n\ndef f():\n    pass\n\n\ndef main():\n    f()\n",
    );
    let found = e.diagnostics("a.scep");
    assert_eq!(found[0]["code"], "E0302");
    let related = &found[0]["relatedInformation"][0];
    assert_eq!(
        related["location"]["range"]["start"],
        json!({ "line": 0, "character": 4 })
    );
}

/// The diagnostics of `scepter check`: code, line and column (from 0), and the message.
fn checked(path: &str, text: &str) -> Vec<(String, u64, u64, String)> {
    let mut smap = SourceMap::new(Source::new(path, text));
    let read = |module: &[String]| {
        let shown = shown_name(module, path);
        let own = || fs::read_to_string(&shown).ok();
        let text = stdlib::find(&shown).map(str::to_string).or_else(own);
        text.map(|t| (shown.clone(), t)).ok_or(shown)
    };
    let found = load_program(&mut smap, &read).and_then(|m| scepter_sema::check(&m));
    let found = found.err().map_or(vec![], |e| e.diagnostics);
    let mut out = Vec::new();
    // With the help that the compiler shows.
    for d in improve_all(&found, &smap) {
        let mut message = d.title.clone();
        if !d.label.is_empty() {
            message += &format!(": {}", d.label);
        }
        if !d.help.is_empty() {
            message += &format!("\nhelp: {}", d.help);
        }
        let line = smap.for_span(d.span).line_text(d.span.line);
        let before = line.chars().take(d.span.col - 1);
        let column: usize = before.map(char::len_utf16).sum();
        out.push((
            d.code.to_string(),
            d.span.line as u64 - 1,
            column as u64,
            message,
        ));
    }
    out.dedup();
    out
}

/// The same four things, from what the editor was sent.
fn shown(d: &Value) -> (String, u64, u64, String) {
    let start = &d["range"]["start"];
    (
        d["code"].as_str().unwrap().to_string(),
        start["line"].as_u64().unwrap(),
        start["character"].as_u64().unwrap(),
        d["message"].as_str().unwrap().to_string(),
    )
}

fn group_had_errors(text: &str) -> bool {
    !checked("x/main.scep", text).is_empty()
}

#[test]
fn the_editor_says_exactly_what_the_compiler_says() {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let mut e = Editor::new("parity", &[]);
            let mut paths = Vec::new();
            for dir in ["tests/corpus", "examples", "examples/ai", "tests/native"] {
                let files = fs::read_dir(repo().join(dir)).unwrap();
                paths.extend(files.map(|f| f.unwrap().path()));
            }
            paths.retain(|p| p.extension().is_some_and(|x| x == "scep"));
            paths.sort();
            let (mut files, mut with_errors) = (0, 0);
            for group in paths.chunks(50) {
                let text = |p: &PathBuf| fs::read_to_string(p).unwrap().replace("\r\n", "\n");
                let name = |k: usize| format!("p{k}.scep");
                for (k, p) in group.iter().enumerate() {
                    e.open(&name(k), &text(p));
                }
                for (k, p) in group.iter().enumerate() {
                    let mut got: Vec<_> = e.diagnostics(&name(k)).iter().map(shown).collect();
                    let mut want = checked("x/main.scep", &text(p));
                    // The names of missing files differ: the program is somewhere else.
                    for m in got.iter_mut().chain(&mut want) {
                        if m.0 == "E0306" {
                            m.3 = String::new();
                        }
                    }
                    assert_eq!(got, want, "{}", p.display());
                    files += 1;
                    with_errors += usize::from(!want.is_empty());
                }
                for k in 0..group.len() {
                    let uri = e.uri(&name(k));
                    let params = json!({ "textDocument": { "uri": uri } });
                    e.notify("textDocument/didClose", params);
                }
                // Closing takes the diagnostics away. Do not mistake that for the next group's answer.
                for (k, p) in group.iter().enumerate() {
                    if group_had_errors(&text(p)) {
                        assert_eq!(e.diagnostics(&name(k)), Vec::<Value>::new());
                    }
                }
            }
            assert!(
                files > 380 && with_errors > 150,
                "{files} files, {with_errors} with errors"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

// ---- hover ----

#[test]
fn hover_shows_types_signatures_and_docs() {
    let mut e = geometry("hover");
    let mut at = |what: &str| e.hover("main.scep", find(MAIN, what));
    let code = |text: &str| format!("```scepter\n{text}\n```");
    assert_eq!(at("|p = Point"), code("(variable) p: geo.Point"));
    assert_eq!(
        at("total += |double"),
        code("def geo.double(v: f64) -> f64") + "\n\nTwice as much."
    );
    assert_eq!(
        at("p.|length"),
        code("def geo.Point.length(self) -> f64") + "\n\nHow far it is from the origin."
    );
    assert_eq!(
        at("|Point(x"),
        code("struct geo.Point") + "\n\nA point in the plane."
    );
    assert_eq!(at("(|x=1.0"), code("(field) geo.Point.x: f64"));
    assert_eq!(at("|LIMIT)"), code("(constant) LIMIT: i64"));
    assert_eq!(at("for |i in"), code("(variable) i: i64"));
    assert_eq!(at("Circle(|r)"), code("(variable) r: f64"));
    assert_eq!(at("case |Circle"), code("(variant) geo.Shape.Circle(f64)"));
    assert_eq!(at("area(|s:"), code("(parameter) s: geo.Shape"));
    assert!(at("|range(LIMIT)").contains("range(start, stop, step)"));
    assert_eq!(at("r * r |* 3.0"), code("f64"), "any expression has a type");
    assert_eq!(at("|def area"), "");
}

const NET: &str = "\
import orb
from orb import nn


def forward(x: Tensor[f32, B, 784], w: Tensor[f32, 784, 10]) -> Tensor[f32, B, 10]:
    y = x @ w
    z = y.transpose(0, 1)
    print(z.size(0), B)
    return orb.softmax(y)


def main():
    layer = nn.linear(4, 2, 1)
    x = orb.zeros(3, 4)
    print(layer.forward(x).exp())
";

#[test]
fn hover_shows_tensor_shapes() {
    let mut e = Editor::new("shapes", &[]);
    e.open("net.scep", NET);
    let mut at = |what: &str| e.hover("net.scep", find(NET, what));
    assert!(at("|y = x").contains("(variable) y: Tensor[f32, B, 10]"));
    assert!(at("|z = y").contains("(variable) z: Tensor[f32, 10, B]"));
    assert!(at("x |@ w").contains("Tensor[f32, B, 10]"));
    assert!(at("print(z.size(0), |B").contains("(dimension) B: i64"));
    assert!(at("|x = orb.zeros").contains("Tensor[f32, 3, 4]"));
    let softmax = at("orb.|softmax");
    assert!(
        softmax.contains("def orb.softmax(x: Tensor[f32, *S, N])"),
        "{softmax}"
    );
    assert!(softmax.contains("Over the last dimension."), "{softmax}");
    assert!(at("|nn.linear").contains("(module) orb.nn"));
    assert!(at(").|exp()").contains("x.exp()"));
}

#[test]
fn a_broken_line_does_not_hide_the_rest() {
    // Half a call, an unfinished string, and a bracket that is never closed.
    for broken in [
        "    q = p.",
        "    print(\"abc",
        "    foo(1, [2",
        "    if x ==",
        "  odd = 1",
    ] {
        let text = format!(
            "def f(a: i64) -> i64:\n    return a\n\n\ndef main():\n    p = f(1)\n{broken}\n    r = p + 1\n    print(r)\n\n\ndef g():\n    s = 1.5\n    print(s)\n"
        );
        let mut e = Editor::new("broken", &[]);
        e.open("a.scep", &text);
        assert!(!e.diagnostics("a.scep").is_empty(), "{broken}");
        let hover = e.hover("a.scep", find(&text, "|s = 1.5"));
        assert!(hover.contains("s: f64"), "after {broken:?}: {hover}");
        let hover = e.hover("a.scep", find(&text, "|p = f(1)"));
        assert!(hover.contains("p: i64"), "before {broken:?}: {hover}");
    }
}

// ---- where things are ----

#[test]
fn go_to_definition_and_type_definition() {
    let mut e = geometry("definition");
    let mut at = |method: &str, what: &str| {
        let answer = e.at(method, "main.scep", find(MAIN, what));
        e.places(&answer).join(" ")
    };
    assert_eq!(at("definition", "+= |double"), "geo.scep:16:4-10");
    assert_eq!(at("definition", "p.|length"), "geo.scep:6:8-14");
    assert_eq!(at("definition", "print(|total"), "main.scep:16:4-9");
    assert_eq!(at("definition", "geo.|Shape)"), "geo.scep:10:5-10");
    assert_eq!(
        at("definition", "|geo.Shape)"),
        "geo.scep:0:0-0",
        "a module is its file"
    );
    assert_eq!(
        at("definition", "import Point, |double"),
        "geo.scep:16:4-10"
    );
    assert_eq!(at("definition", "Shape.|Circle(1"), "geo.scep:11:4-10");
    assert_eq!(at("definition", "return |r *"), "main.scep:8:20-21");
    assert_eq!(at("definition", "|print"), "nowhere:null:null-null");
    assert_eq!(at("typeDefinition", "(|p.length"), "geo.scep:1:7-12");
    assert_eq!(at("typeDefinition", "match |s"), "geo.scep:10:5-10");
    assert_eq!(
        at("typeDefinition", "print(|total"),
        "nowhere:null:null-null"
    );
}

#[test]
fn definitions_in_the_standard_library_can_be_opened() {
    let mut e = Editor::new("library", &[]);
    e.open("net.scep", NET);
    let answer = e.at("definition", "net.scep", find(NET, "nn.|linear"));
    let uri = answer["uri"].as_str().unwrap();
    assert!(uri.ends_with("stdlib/orb/nn.scep"), "{uri}");
    let path = uri
        .trim_start_matches("file:///")
        .replace("%3A", ":")
        .replace("%20", " ");
    let path = if cfg!(windows) {
        path
    } else {
        format!("/{path}")
    };
    let text = fs::read_to_string(path).unwrap();
    let line = answer["range"]["start"]["line"].as_u64().unwrap() as usize;
    assert!(text.lines().nth(line).unwrap().starts_with("def linear("));
}

#[test]
fn references_reach_every_file() {
    let other = "from geo import double\n\n\ndef main():\n    print(double(1.0))\n";
    let files = [
        ("geo.scep", GEO),
        ("main.scep", MAIN),
        ("sub/x.scep", MAIN),
        ("other.scep", other),
    ];
    let mut e = Editor::new("references", &files);
    e.open("main.scep", MAIN);
    let answer = e.at("references", "main.scep", find(MAIN, "+= |double"));
    // `sub/x.scep` imports `sub/geo.scep`, which does not exist: that is another `double`.
    let want = [
        "geo.scep:16:4-10",
        "main.scep:18:17-23",
        "main.scep:1:23-29",
        "other.scep:0:16-22",
        "other.scep:4:10-16",
    ];
    assert_eq!(e.places(&answer), want);
    // From the definition, in a file that is not open yet, and for a field.
    e.open("geo.scep", GEO);
    let answer = e.at("references", "geo.scep", find(GEO, "def |double"));
    assert_eq!(e.places(&answer), want);
    let answer = e.at("references", "geo.scep", find(GEO, "|x: f64"));
    let want = [
        "geo.scep:2:4-5",
        "geo.scep:7:25-26",
        "geo.scep:7:34-35",
        "main.scep:15:14-15",
    ];
    assert_eq!(e.places(&answer), want);
}

#[test]
fn names_in_different_scopes_are_different_names() {
    let text = "\
def main():
    for i in range(2):
        x = i
        print(x)
    for i in range(3):
        x = 2.0
        x += 1.0
        print(x, i)
";
    let mut e = Editor::new("scopes", &[]);
    e.open("a.scep", text);
    let mut at = |what: &str| {
        let found = e.at("documentHighlight", "a.scep", find(text, what));
        let found = found.as_array().unwrap().iter();
        let line = |h: &Value| h["range"]["start"]["line"].as_u64().unwrap();
        found.map(|h| (line(h), h["kind"] == 3)).collect::<Vec<_>>()
    };
    assert_eq!(at("|x = i"), [(2, true), (3, false)]);
    assert_eq!(at("|x = 2.0"), [(5, true), (6, true), (7, false)]);
    assert_eq!(at("print(x, |i"), [(4, true), (7, false)]);
}

// ---- outlines and formatting ----

#[test]
fn the_outline_has_members_and_whole_ranges() {
    let mut e = geometry("outline");
    e.open("geo.scep", GEO);
    let answer = e.about("documentSymbol", "geo.scep");
    let line = |s: &Value| {
        format!(
            "{} {} {} {}-{}",
            s["kind"],
            s["name"].as_str().unwrap(),
            s["detail"].as_str().unwrap_or("-"),
            s["range"]["start"]["line"],
            s["range"]["end"]["line"]
        )
    };
    let mut out = Vec::new();
    for s in answer.as_array().unwrap() {
        out.push(line(s));
        let children = s["children"].as_array().into_iter().flatten();
        out.extend(children.map(|c| format!("  {}", line(c))));
    }
    let want = [
        "23 Point - 1-7",
        "  8 x f64 2-2",
        "  8 y f64 3-3",
        "  6 length (self) -> f64 6-7",
        "10 Shape - 10-12",
        "  22 Circle - 11-11",
        "  22 Empty - 12-12",
        "12 double (v: f64) -> f64 16-17",
    ];
    // The `##` lines above a definition are not part of its range.
    assert_eq!(out, want);
}

#[test]
fn workspace_symbols_are_found_by_some_of_their_letters() {
    let mut e = geometry("workspace");
    let answer = e.request("workspace/symbol", json!({ "query": "dbl" }));
    let names: Vec<&str> = answer
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["double"]);
    let all = e.request("workspace/symbol", json!({ "query": "" }));
    assert_eq!(all.as_array().unwrap().len(), 11);
}

#[test]
fn formatting_is_scepter_fmt() {
    let ugly = "def main():\n    x=1\n    y = 2\n    print( x,y )\n";
    let mut e = Editor::new("format", &[]);
    e.open("a.scep", ugly);
    let edits = e.about("formatting", "a.scep");
    assert_eq!(
        edits.as_array().unwrap().len(),
        2,
        "only the lines that change"
    );
    let params = json!({
        "textDocument": { "uri": e.uri("a.scep") },
        "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 2, "character": 0 } },
        "options": { "tabSize": 4, "insertSpaces": true },
    });
    let edits = e.request("textDocument/rangeFormatting", params);
    assert_eq!(edits.as_array().unwrap().len(), 1);
    assert_eq!(edits[0]["newText"], "    x = 1\n");
    e.change("a.scep", 2, json!([{ "text": "def main(\n" }]));
    assert_eq!(
        e.about("formatting", "a.scep"),
        Value::Null,
        "not with an error in it"
    );
}

// ---- the protocol ----

#[test]
fn unknown_requests_and_files_are_answered() {
    let mut e = Editor::new("protocol", &[]);
    let error = e.ask("textDocument/nonsense", json!({})).unwrap_err();
    assert_eq!(error["code"], -32601);
    let error = e.ask("textDocument/hover", json!({ "x": 1 })).unwrap_err();
    assert_eq!(error["code"], -32602);
    assert_eq!(e.at("hover", "not there.scep", (0, 0)), Value::Null);
    e.notify("$/cancelRequest", json!({ "id": 1 }));
    // A message that makes no sense is logged, and the server goes on.
    e.notify("textDocument/didOpen", json!({ "textDocument": 7 }));
    e.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": "::", "version": 1 } }),
    );
    assert_eq!(e.at("hover", "not there.scep", (0, 0)), Value::Null);
    assert_eq!(e.log.len(), 2, "{:?}", e.log);
    assert_eq!(e.request("shutdown", Value::Null), Value::Null);
}

// ---- speed ----

/// A program of about `lines` lines with structs, calls and tensors.
fn long_program(lines: usize) -> String {
    let mut text = String::from("import orb\nfrom orb import nn\n");
    let mut n = 0;
    while text.lines().count() < lines - 4 {
        text += &format!(
            "\n\nstruct S{n}:\n    a: f64\n    b: list[i64]\n\n    def sum(self) -> f64:\n        t = self.a\n        for v in self.b:\n            t += f64(v) * {n}.5\n        return t\n\n\ndef run{n}(x: Tensor[f32, B, 8], s: S{n}) -> Tensor[f32, B, 8]:\n    y = orb.gelu(x * 2.0 + 1.0)\n    if s.sum() > 3.0:\n        y = y - x.mean(-1, keepdim=True)\n    return y\n"
        );
        n += 1;
    }
    text + "\n\ndef main():\n    print(1)\n"
}

#[test]
fn a_long_file_is_checked_quickly() {
    let text = long_program(1000);
    assert!((990..1030).contains(&text.lines().count()));
    let mut e = Editor::new("latency", &[]);
    e.open("a.scep", &text);
    assert_eq!(e.diagnostics("a.scep"), Vec::<Value>::new());
    let mut times = Vec::new();
    for i in 0..11 {
        // Break and repair the last line; what counts is the time after the pause of 200 ms.
        let new = if i % 2 == 0 {
            "print(nope)"
        } else {
            "print(1)"
        };
        let changed = text.replace("print(1)", new);
        let started = Instant::now();
        e.change("a.scep", i + 2, json!([{ "text": changed }]));
        assert_eq!(e.diagnostics("a.scep").len(), usize::from(i % 2 == 0));
        times.push(started.elapsed().saturating_sub(Duration::from_millis(200)));
    }
    // The slowest question: what follows a dot on a line that does not parse yet.
    let unfinished = text.replace(
        "print(1)",
        "s = S3(1.0, [])
    print(s.",
    );
    e.change("a.scep", 99, json!([{ "text": unfinished }]));
    let at = find(&unfinished, "print(s.|");
    let mut waits = Vec::new();
    for _ in 0..11 {
        let started = Instant::now();
        let offered = e.at("completion", "a.scep", at);
        waits.push(started.elapsed());
        assert_eq!(offered.as_array().unwrap().len(), 3);
    }
    waits.sort();
    println!(
        "completion there: median {:?}, slowest {:?}",
        waits[5], waits[10]
    );
    times.sort();
    println!(
        "1,000 lines: median {:?}, slowest {:?}",
        times[5], times[10]
    );
    // The goal is 300 ms for an optimized server; tests run a debug build on a busy machine.
    let limit = if cfg!(debug_assertions) { 3000 } else { 300 };
    assert!(times[5] < Duration::from_millis(limit), "{times:?}");
}

const PYTHON: &str = "from python import numpy as np, json
from python.os import path


def main():
    a = np.zeros([2, 3], dtype=\"float32\")
    n = int(a.size)
    print(n, json.dumps([1]), path.sep, a[0, 1:])
";

#[test]
fn modules_of_python_are_names_like_all_others() {
    let mut e = Editor::new("python", &[("a.scep", PYTHON)]);
    e.open("a.scep", PYTHON);
    let found = e.diagnostics("a.scep");
    assert!(found.is_empty(), "{found:?}");
    let code = |text: &str| format!("```scepter\n{text}\n```");
    assert_eq!(
        e.hover("a.scep", find(PYTHON, "|np.zeros")),
        code("(from Python) np: py = numpy")
    );
    assert_eq!(
        e.hover("a.scep", find(PYTHON, "|path.sep")),
        code("(from Python) path: py = os.path")
    );
    assert_eq!(
        e.hover("a.scep", find(PYTHON, "|a = np")),
        code("(variable) a: py")
    );
    assert_eq!(
        e.hover("a.scep", find(PYTHON, "|n = int")),
        code("(variable) n: i64")
    );
    let there = e.at("definition", "a.scep", find(PYTHON, "|np.zeros"));
    assert_eq!(
        there["range"]["start"],
        json!({ "line": 0, "character": 28 })
    );
    let offered = e.at("completion", "a.scep", find(PYTHON, "import |numpy"));
    assert!(offered.to_string().contains("\"pandas\""), "{offered}");
}

#[test]
fn decorators_are_offered_and_documentation_goes_above_them() {
    let text = "## Adds one.\n@export\ndef f(x: i64) -> i64:\n    return x + 1\n\n\n@\n";
    let mut e = Editor::new("decorators", &[("a.scep", text)]);
    e.open("a.scep", text);
    let offered = e.at("completion", "a.scep", (6, 1));
    assert!(offered.to_string().contains("\"export\""), "{offered}");
    let good = "## Adds one.\n@export\ndef f(x: i64) -> i64:\n    return x + 1\n";
    e.change("a.scep", 2, json!([{ "text": good }]));
    assert!(e.diagnostics("a.scep").is_empty(), "no `main` is needed");
    assert!(e.hover("a.scep", find(good, "|f(x")).contains("Adds one."));
}

const SCRIPT: &str = "def total() -> i64:
    return count + 1


count = 1
print(total(), count)
with Door(count) as d:
    print(d)


struct Door:
    n: i64

    def __enter__(self) -> str:
        return str(self.n)

    def __exit__(self):
        pass
";

#[test]
fn variables_at_the_top_level_are_known_in_functions() {
    let mut e = Editor::new("script", &[("a.scep", SCRIPT)]);
    e.open("a.scep", SCRIPT);
    let found = e.diagnostics("a.scep");
    assert!(found.is_empty(), "{found:?}");
    let code = |text: &str| format!("```scepter\n{text}\n```");
    assert_eq!(
        e.hover("a.scep", find(SCRIPT, "return |count")),
        code("(variable) count: i64")
    );
    assert_eq!(
        e.hover("a.scep", find(SCRIPT, "print(|d)")),
        code("(variable) d: str")
    );
    let there = e.at("definition", "a.scep", find(SCRIPT, "return |count"));
    assert_eq!(
        there["range"]["start"],
        json!({ "line": 4, "character": 0 })
    );
    // They are offered where they are known, and so are the words that start a line there.
    let mut offered = |place: &str| {
        let all = e.at("completion", "a.scep", find(SCRIPT, place));
        let items = all.as_array().or_else(|| all["items"].as_array()).unwrap();
        let labels = items
            .iter()
            .map(|i| i["label"].as_str().unwrap().to_string());
        labels.collect::<Vec<_>>()
    };
    let has = |all: &[String], name: &str| all.iter().any(|l| l == name);
    for place in [
        "return |count",
        "print(total(), |count",
        "with Door(|count",
        "return str(|self",
    ] {
        assert!(has(&offered(place), "count"), "{place}");
    }
    let first = offered("|count = 1");
    for name in ["count", "d"] {
        assert!(!has(&first, name), "{name} comes later");
    }
    for name in ["print", "with", "def", "struct", "total"] {
        assert!(has(&first, name), "{name}");
    }
    // `with` looks for these two names.
    let (line, character) = find(SCRIPT, "def |__exit__");
    let at = json!({ "textDocument": { "uri": e.uri("a.scep") }, "position": { "line": line, "character": character } });
    let refused = e.ask("textDocument/prepareRename", at).unwrap_err();
    assert!(refused.to_string().contains("`with` calls"), "{refused}");
    // All four places: the function too.
    let (line, character) = find(SCRIPT, "|count = 1");
    let edits = e.request(
        "textDocument/rename",
        json!({
            "textDocument": { "uri": e.uri("a.scep") },
            "position": { "line": line, "character": character },
            "newName": "number"
        }),
    );
    assert_eq!(
        edits.to_string().matches("\"number\"").count(),
        4,
        "{edits}"
    );
}
