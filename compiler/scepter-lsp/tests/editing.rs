//! Completion, signature help, rename, quick fixes, hints, colours and folding, through the real server.
//! Edits are not only compared: they are applied, and the result has to be what the compiler accepts.

mod common;

use common::{Editor, find, same_uri};
use lsp_types::TextEdit;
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
    Rect(f64, f64)
    Empty


## Twice as much.
def double(v: f64) -> f64:
    return v * 2.0
";

/// The text with the `|` taken out, and the place where it was.
fn marked(text: &str) -> (String, (u32, u32)) {
    let before = &text[..text.find('|').expect("a | in the text")];
    let line = before.matches('\n').count() as u32;
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count() as u32;
    (text.replacen('|', "", 1), (line, column))
}

fn editor(name: &str) -> Editor {
    Editor::new(name, &[("geo.scep", GEO)])
}

/// Ask at the `|` of a text.
fn ask(e: &mut Editor, method: &str, text: &str) -> Value {
    let (text, at) = marked(text);
    e.open("a.scep", &text);
    e.at(method, "a.scep", at)
}

/// The names that are offered at the `|`, in the order in which they are shown.
fn offered(e: &mut Editor, text: &str) -> Vec<String> {
    let answer = ask(e, "completion", text);
    let mut items = answer.as_array().unwrap().clone();
    items.sort_by_key(|i| i["sortText"].as_str().unwrap().to_string());
    let label = |i: &Value| i["label"].as_str().unwrap().to_string();
    items.iter().map(label).collect()
}

#[track_caller]
fn has(names: &[String], wanted: &str) {
    for w in wanted.split(' ') {
        assert!(names.iter().any(|n| n == w), "{w} is missing in {names:?}");
    }
}

#[track_caller]
fn lacks(names: &[String], unwanted: &str) {
    for w in unwanted.split(' ') {
        assert!(!names.iter().any(|n| n == w), "{w} is in {names:?}");
    }
}

// ---- completion ----

#[test]
fn completion_knows_what_is_visible() {
    let mut e = editor("visible");
    let text = "N: i64 = 1\n\n\ndef f(a: i64):\n    b = 1\n    if a > 0:\n        c = 2\n        |\n    d = 3\n    print(d)\n\n\ndef main():\n    z = 1\n    f(z)\n";
    let names = offered(&mut e, text);
    assert_eq!(names[..3], ["a", "b", "c"], "the closest first");
    has(&names, "N f main print range Tensor i64 while return");
    lacks(&names, "d z def");
    // Outside of the inner block, on an empty line that is indented less.
    let names = offered(&mut e, &text.replace("        |\n", "    |\n"));
    has(&names, "a b");
    lacks(&names, "c d");
    // Loop variables, names in patterns, and sizes.
    let text = "def g(x: Tensor[f32, B, *S], o: Option[i64]):\n    for i in range(3):\n        print(|)\n    match o:\n        case Some(v):\n            print(v)\n        case Nothing:\n            pass\n";
    let names = offered(&mut e, text);
    has(&names, "x o i B True");
    lacks(&names, "v *S while");
    let names = offered(
        &mut e,
        &text.replace("(|)", "()").replace("print(v)", "print(|)"),
    );
    has(&names, "x o v");
    lacks(&names, "i");
}

#[test]
fn completion_after_a_dot() {
    let mut e = editor("dot");
    let program = |line: &str| {
        format!(
            "import geo\nimport orb\nfrom geo import Point\nfrom orb import nn\n\n\ndef loss(w: Tensor[f32, N]) -> Tensor[f32]:\n    return w.sum()\n\n\ndef main():\n    p = Point(1.0, 2.0)\n    xs = [p]\n    r = value_and_grad(loss)(orb.ones(3))\n{line}\n    print(p, xs, r.value, nn.linear(1, 1, 1))\n"
        )
    };
    let mut at = |line: &str| offered(&mut e, &program(line));
    // Nothing after the dot yet: the line does not parse.
    assert_eq!(at("    p.|"), ["x", "y", "length"]);
    assert_eq!(at("    print(p.|"), ["x", "y", "length"], "an open bracket");
    assert_eq!(at("    q = 1.0 + xs[0].le|"), ["x", "y", "length"]);
    assert_eq!(
        at("    if p.|:\n        pass"),
        ["x", "y", "length"],
        "a line with a block"
    );
    assert_eq!(
        at("    if p.|\n        pass"),
        ["x", "y", "length"],
        "without its colon"
    );
    assert_eq!(
        at("    print(\n        1,\n        p.|\n    )"),
        ["x", "y", "length"]
    );
    has(&at("    xs.|"), "append pop sort");
    assert_eq!(at("    r.|"), ["grad", "value"]);
    assert_eq!(at("    geo.|"), ["Point", "Shape", "double"]);
    assert_eq!(at("    s = geo.Shape.|"), ["Circle", "Empty", "Rect"]);
    let orb = at("    orb.|");
    has(&orb, "softmax attention zeros parameters step");
    let nn = at("    nn.|");
    has(&nn, "Linear linear layer_norm");
    lacks(&nn, "_uniform");
    has(&at("    r.grad.|"), "sum exp transpose tolist");
    assert_eq!(at("    x = 1.|"), Vec::<String>::new());
    assert_eq!(at("    nobody.|"), Vec::<String>::new());
}

#[test]
fn completion_of_imports_fields_and_nothing() {
    let mut e = editor("imports");
    let main = "\n\n\ndef main():\n    pass\n";
    let names = offered(&mut e, &format!("import |{main}"));
    has(&names, "geo orb orb.nn std.math");
    let names = offered(&mut e, &format!("import orb.|{main}"));
    has(&names, "data nn optim io.gguf");
    let names = offered(&mut e, &format!("from orb.io import |{main}"));
    has(&names, "config gguf json safetensors");
    let names = offered(&mut e, &format!("from |{main}"));
    has(&names, "geo std.math");
    let names = offered(&mut e, &format!("from geo import |{main}"));
    assert_eq!(names, ["Point", "Shape", "double"]);
    let names = offered(&mut e, &format!("from orb import nn, |{main}"));
    has(&names, "nn optim softmax");
    assert!(names.iter().all(|n| !n.contains('.')), "{names:?}");
    let names = offered(&mut e, "import orb\n|\n\n\ndef main():\n    pass\n");
    assert_eq!(names, ["def", "enum", "from", "import", "model", "struct"]);

    let body = |line: &str| format!("from geo import Point\n\n\ndef main():\n    {line}\n");
    let names = offered(&mut e, &body("p = Point(|)"));
    assert_eq!(names[..2], ["x=", "y="]);
    let names = offered(&mut e, &body("p = Point(x=1.0, |"));
    assert_eq!(names[..2], ["x=", "y="]);
    for quiet in ["print(\"a|\")", "x = 1  # a|", "for i|", "x = 12|"] {
        assert_eq!(
            offered(&mut e, &body(quiet)),
            Vec::<String>::new(),
            "{quiet}"
        );
    }
}

#[test]
fn completion_offers_the_cases_of_a_match() {
    let mut e = editor("patterns");
    let text = "import geo


def f(s: geo.Shape, b: bool):
    match b:
        case True:
            match s:
                case |
        case False:
            pass
";
    let answer = ask(&mut e, "completion", text);
    let items = answer.as_array().unwrap().iter();
    let texts: Vec<&str> = items
        .map(|i| i["insertText"].as_str().unwrap_or("-"))
        .collect();
    assert_eq!(texts, ["Circle(_)", "Rect(_, _)", "Empty", "-", "-"]);
    let outer = text
        .replace(
            "case |",
            "case _:
                    pass",
        )
        .replace("case False", "case |");
    assert_eq!(offered(&mut e, &outer), ["False", "True", "_"]);
}

#[test]
fn completion_explains_itself() {
    let mut e = editor("explains");
    let text = "from geo import double\n\n\ndef main():\n    x = dou|\n";
    let answer = ask(&mut e, "completion", text);
    let items = answer.as_array().unwrap();
    let item = items.iter().find(|i| i["label"] == "double").unwrap();
    assert_eq!(item["detail"], "def geo.double(v: f64) -> f64");
    assert_eq!(item["documentation"]["value"], "Twice as much.");
    assert_eq!(item["kind"], 3);
}

// ---- signature help ----

#[test]
fn signature_help_follows_the_arguments() {
    let mut e = editor("signature");
    let mut at = |line: &str| -> String {
        let text = format!(
            "import geo\nfrom geo import Point, double\nfrom orb import nn\n\n\ndef main():\n    p = Point(1.0, 2.0)\n    {line}\n    print(p)\n"
        );
        let answer = ask(&mut e, "signatureHelp", &text);
        if answer.is_null() {
            return String::new();
        }
        let s = &answer["signatures"][answer["activeSignature"].as_u64().unwrap() as usize];
        let label = s["label"].as_str().unwrap();
        let active = s["activeParameter"].as_u64().unwrap() as usize;
        let place = |k: usize| s["parameters"][active]["label"][k].as_u64().unwrap_or(0) as usize;
        format!("{label} [{}]", &label[place(0)..place(1)])
    };
    assert_eq!(at("double(|"), "geo.double(v: f64) -> f64 [v: f64]");
    assert_eq!(at("double(|)"), "geo.double(v: f64) -> f64 [v: f64]");
    let point = "geo.Point(x: f64, y: f64)";
    assert_eq!(at("q = Point(1.0, |"), format!("{point} [y: f64]"));
    assert_eq!(at("q = Point(y=|"), format!("{point} [y: f64]"));
    assert_eq!(at("q = Point(double(1.0), |)"), format!("{point} [y: f64]"));
    assert_eq!(
        at("q = Point(double(|"),
        "geo.double(v: f64) -> f64 [v: f64]"
    );
    assert_eq!(
        at("q = Point(\n        1.0,\n        |\n    )"),
        format!("{point} [y: f64]")
    );
    assert_eq!(at("for i in range(1, |"), "range(start, stop) [stop]");
    assert_eq!(
        at("geo.Shape.Rect(1.0, |"),
        "geo.Shape.Rect(f64, f64) [f64]"
    );
    assert_eq!(at("p.length(|"), "geo.Point.length(self) -> f64 []");
    let linear = at("nn.linear(4, |");
    assert!(
        linear.contains("orb.nn.linear(inputs: i64, outputs: i64, seed: i64)"),
        "{linear}"
    );
    assert!(linear.ends_with("[outputs: i64]"), "{linear}");
    assert_eq!(at("print(p)|"), "", "outside of the brackets");
    assert_eq!(at("nobody(|"), "");
    let header = "def f(a: i64, |b: i64):\n    pass\n";
    assert_eq!(ask(&mut e, "signatureHelp", header), Value::Null);
}

// ---- rename ----

/// The files after a workspace edit.
fn after(e: &Editor, edit: &Value, files: &[(&str, &str)]) -> Vec<String> {
    let changes = edit["changes"].as_object().unwrap();
    let mut left = changes.len();
    let mut out = Vec::new();
    for (name, text) in files {
        let ours = changes.iter().find(|(uri, _)| same_uri(uri, &e.uri(name)));
        left -= usize::from(ours.is_some());
        let edits = ours.map_or(json!([]), |(_, edits)| edits.clone());
        let edits: Vec<TextEdit> = serde_json::from_value(edits).unwrap();
        out.push(scepter_lsp::features::apply(text, &edits));
    }
    assert_eq!(left, 0, "another file was changed: {edit}");
    out
}

const USER: &str = "\
from geo import Point, double


def area(s: Tensor[f32, B, 2], total: f64) -> f64:
    for i in range(B):
        total += double(f64(i))
    return total


def main():
    total = Point(x=1.0, y=2.0)
    print(total.x, total.length(), double(total.y))
";

fn rename(e: &mut Editor, what: &str, new: &str) -> Result<Value, String> {
    let at = find(USER, what);
    let params = json!({
        "textDocument": { "uri": e.uri("user.scep") },
        "position": { "line": at.0, "character": at.1 },
        "newName": new,
    });
    let answer = e.ask("textDocument/rename", params);
    answer.map_err(|e| e["message"].as_str().unwrap().to_string())
}

#[test]
fn rename_changes_every_use_and_nothing_else() {
    let files = [("user.scep", USER), ("geo.scep", GEO)];
    let mut e = Editor::new("rename", &files);
    e.open("user.scep", USER);
    let mut check = |what: &str, new: &str, user: &str, geo: &str| {
        let edit = rename(&mut e, what, new).unwrap_or_else(|why| panic!("{what}: {why}"));
        let got = after(&e, &edit, &files);
        assert_eq!(got[0], user, "{what}");
        assert_eq!(got[1], geo, "{what}");
    };
    // A function, with the import and the definition in the other file.
    let geo = GEO.replace("double", "twice");
    check(
        "double(f64",
        "twice",
        &USER.replace("double", "twice"),
        &geo,
    );
    // A field: where it is read, and where the struct is built.
    let user = USER
        .replace("(x=", "(across=")
        .replace("total.x", "total.across");
    let geo = GEO
        .replace("x: f64", "across: f64")
        .replace("self.x", "self.across");
    check("total.|x", "across", &user, &geo);
    // Two variables called `total`: only the one of `main`.
    let (first, second) = USER.split_at(USER.find("def main").unwrap());
    let user = first.to_string() + &second.replace("total", "p");
    check("total = Point", "p", &user, GEO);
    let user = first.replace("total", "sum") + second;
    check("total +=", "sum", &user, GEO);
    // A size in a shape is used as a number.
    let user = USER
        .replace("f32, B,", "f32, Rows,")
        .replace("range(B)", "range(Rows)");
    check("range(|B)", "Rows", &user, GEO);
    // A method.
    let user = USER.replace("length", "size");
    check("length", "size", &user, &GEO.replace("length", "size"));
}

#[test]
fn rename_refuses_what_would_break_the_program() {
    let mut e = Editor::new("refuse", &[("user.scep", USER), ("geo.scep", GEO)]);
    e.open("user.scep", USER);
    let mut why = |what: &str, new: &str| rename(&mut e, what, new).unwrap_err();
    assert!(why("total +=", "2x").contains("is not a name"));
    assert!(why("total +=", "match").contains("word of the language"));
    assert!(why("total +=", "let").contains("word of the language"));
    let clash = "already means something else";
    // Another parameter, a loop variable, a function that is called, a field that exists.
    assert!(why("total: f64", "s").contains(clash));
    assert!(why("total: f64", "i").contains(clash));
    assert!(why("total: f64", "double").contains(clash));
    assert!(why("total.|x", "y").contains(clash));
    assert!(why("double(f64", "Point").contains(clash));
    assert!(why("|range", "span").contains("part of the language"));
    assert!(why("|main", "start").contains("called `main`"));
    assert!(why("|geo", "geometry").contains("rename the file"));
    assert!(why("|return", "x").contains("no name here"));
    // A file that uses the name and does not parse could hide a use.
    let broken = GEO.to_string() + "\n\ndef broken(:\n    double(1.0)\n";
    e.open("geo.scep", &broken);
    let why = rename(&mut e, "double(f64", "twice").unwrap_err();
    assert!(why.contains("fix it first"), "{why}");
    assert!(
        rename(&mut e, "total = Point", "p").is_ok(),
        "a variable is only here"
    );
}

#[test]
fn rename_never_turns_two_variables_into_one() {
    // The compiler accepts the result: `b = 2` would just be another assignment. It prints 2 2.
    let text = "def main():
    a = 1
    b = 2
    print(a, b)
";
    let mut e = Editor::new("merge", &[]);
    e.open("a.scep", text);
    for (what, new) in [("|a = 1", "b"), ("|b = 2", "a")] {
        let at = find(text, what);
        let params = json!({
            "textDocument": { "uri": e.uri("a.scep") },
            "position": { "line": at.0, "character": at.1 },
            "newName": new,
        });
        let why = e.ask("textDocument/rename", params).unwrap_err();
        let why = why["message"].as_str().unwrap();
        assert!(why.contains("already means something else"), "{why}");
    }
}

#[test]
fn rename_can_be_asked_about_first() {
    let mut e = Editor::new("prepare", &[("user.scep", USER), ("geo.scep", GEO)]);
    e.open("user.scep", USER);
    let answer = e.at("prepareRename", "user.scep", find(USER, "total.leng|th"));
    assert_eq!(answer["placeholder"], "length");
    let start = find(USER, "total.|length");
    assert_eq!(
        answer["range"]["start"],
        json!({ "line": start.0, "character": start.1 })
    );
    let at = find(USER, "|print");
    let params = json!({
        "textDocument": { "uri": e.uri("user.scep") },
        "position": { "line": at.0, "character": at.1 },
    });
    assert!(e.ask("textDocument/prepareRename", params).is_err());
}

// ---- quick fixes ----

/// Take the first fix whose title starts with `title`, for the first problem, and return the new text.
fn fix(e: &mut Editor, text: &str, title: &str) -> String {
    e.open("a.scep", text);
    let found = e.diagnostics("a.scep");
    assert!(!found.is_empty(), "no problem in\n{text}");
    let params = json!({
        "textDocument": { "uri": e.uri("a.scep") },
        "range": found[0]["range"],
        "context": { "diagnostics": [found[0]] },
    });
    let answer = e.request("textDocument/codeAction", params);
    let titles: Vec<&str> = answer
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].as_str().unwrap())
        .collect();
    let action = titles.iter().position(|t| t.starts_with(title));
    let action = action.unwrap_or_else(|| panic!("no {title:?} in {titles:?}"));
    let action = &answer[action];
    assert_eq!(action["kind"], "quickfix");
    assert_eq!(action["diagnostics"][0]["code"], found[0]["code"]);
    let new = after(e, &action["edit"], &[("a.scep", text)]).remove(0);
    // Whatever was fixed is gone.
    e.change("a.scep", 2, json!([{ "text": new }]));
    assert_eq!(e.diagnostics("a.scep"), Vec::<Value>::new(), "{new}");
    let uri = e.uri("a.scep");
    e.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": uri } }),
    );
    new
}

#[test]
fn quick_fixes_fix() {
    let mut e = editor("fixes");
    let mut check = |text: &str, title: &str, want: &str| {
        assert_eq!(fix(&mut e, text, title), want);
    };
    let main = |body: &str| format!("def main():\n    {body}\n");
    check(
        &main("total = 1\n    print(totl)"),
        "Change to `total`",
        &main("total = 1\n    print(total)"),
    );
    let point = |s: &str| format!("from geo import Point\n\n\ndef main():\n    {s}\n");
    check(
        &point("print(Point(1.0, 2.0).lenght())"),
        "Change to `length`",
        &point("print(Point(1.0, 2.0).length())"),
    );
    let s = |field: &str| {
        format!("struct S:\n    width: f64\n\n\ndef main():\n    print(S({field}=1.0))\n")
    };
    check(&s("widht"), "Change to `width`", &s("width"));
    let f = |call: &str| {
        format!("def f(v: f64):\n    print(v)\n\n\ndef main():\n    n = 3\n    {call}\n")
    };
    check(
        &f("f(n * 2)"),
        "Convert with `f64(...)`",
        &f("f(f64(n * 2))"),
    );
    check(
        &main("n = 1\n    print(\"n is \" + n)"),
        "Convert with `str(...)`",
        &main("n = 1\n    print(\"n is \" + str(n))"),
    );
    let t = |arg: &str| {
        format!(
            "import orb\n\n\ndef f(x: Tensor[f32, N]):\n    print(x)\n\n\ndef main():\n    y = orb.ones(2).to_f64()\n    f({arg})\n"
        )
    };
    check(&t("y"), "Convert with `.to_f32()`", &t("y.to_f32()"));
    check(
        &t("y + y"),
        "Convert with `.to_f32()`",
        &t("(y + y).to_f32()"),
    );
}

#[test]
fn missing_imports_are_added_in_the_right_place() {
    let mut e = editor("add imports");
    let body = "\n\n\n## The start.\ndef main():\n    print(double(1.0))\n";
    let with = |imports: &str| format!("# A program.\n\n{imports}{body}");
    let text = format!("# A program.\n{body}");
    let new = fix(&mut e, &text, "Add `from geo import double`");
    assert_eq!(new, with("from geo import double"));
    let new = fix(
        &mut e,
        &with("from geo import Point"),
        "Add `from geo import double`",
    );
    assert_eq!(new, with("from geo import Point\nfrom geo import double"));
    let text = "def main():\n    print(nn.linear(1, 1, 1).weight)\n";
    let new = fix(&mut e, text, "Add `from orb import nn`");
    assert_eq!(new, format!("from orb import nn\n\n\n{text}"));
    let text = "def main():\n    print(orb.ones(2))\n";
    assert_eq!(
        fix(&mut e, text, "Add `import orb`"),
        format!("import orb\n\n\n{text}")
    );
}

#[test]
fn missing_cases_are_added() {
    let mut e = editor("cases");
    let program = |cases: &str| {
        format!(
            "import geo\n\n\ndef f(s: geo.Shape):\n    match s:\n        case Circle(r):\n            print(r)\n{cases}    print(1)\n\n\ndef main():\n    f(geo.Shape.Empty)\n"
        )
    };
    let two = "        case Rect(_, _):\n            pass\n        case Empty:\n            pass\n";
    let rest = "        case _:\n            pass\n";
    assert_eq!(
        fix(&mut e, &program(""), "Add the 2 missing cases"),
        program(two)
    );
    assert_eq!(fix(&mut e, &program(""), "Add `case _:`"), program(rest));
    let text = |more: &str| {
        format!(
            "def main():\n  b = True\n  if b:\n    match b:\n      case True:\n        print(1)\n{more}  print(2)\n"
        )
    };
    let new = fix(&mut e, &text(""), "Add `case False:`");
    assert_eq!(
        new,
        text("      case False:\n        pass\n"),
        "indented like the others"
    );
}

// ---- hints, colours, folding ----

const NET: &str = "\
import orb


def f(x: Tensor[f32, B, 784], w: Tensor[f32, 784, 10]) -> Tensor[f32, B, 10]:
    y = x @ w
    n = y.size(0)
    y = y * 2.0
    n = n + 1
    name = \"f\"
    k: i64 = 2
    print(n, name, k)
    return orb.relu(y)


def main():
    pass
";

fn hints(e: &mut Editor) -> Vec<String> {
    let params = json!({
        "textDocument": { "uri": e.uri("net.scep") },
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 99, "character": 0 } },
    });
    let answer = e.request("textDocument/inlayHint", params);
    let show = |h: &Value| {
        let at = &h["position"];
        let label = h["label"].as_str().unwrap();
        format!("{}:{}{label}", at["line"], at["character"])
    };
    answer.as_array().unwrap().iter().map(show).collect()
}

#[test]
fn inlay_hints_show_types_and_shapes() {
    let mut e = Editor::new("hints", &[]);
    e.open("net.scep", NET);
    let shapes = [
        "4:5: Tensor[f32, B, 10]",
        "6:5: Tensor[f32, B, 10]",
        "11:22  Tensor[f32, B, 10]",
    ];
    let all = [shapes[0], "5:5: i64", shapes[1], shapes[2]];
    assert_eq!(hints(&mut e), all);
    let set = |types: bool, shapes: bool| {
        let hints = json!({ "types": types, "shapes": shapes });
        json!({ "settings": { "scepter": { "inlayHints": hints } } })
    };
    e.notify("workspace/didChangeConfiguration", set(false, true));
    assert_eq!(hints(&mut e), shapes);
    e.notify("workspace/didChangeConfiguration", set(true, false));
    assert_eq!(hints(&mut e), ["5:5: i64"]);
    let refresh = "workspace/inlayHint/refresh";
    assert_eq!(
        e.asked,
        [refresh, refresh],
        "the editor is told to ask again"
    );
}

#[test]
fn semantic_tokens_colour_by_meaning() {
    let mut e = Editor::new("colours", &[("geo.scep", GEO)]);
    let text = "\
from geo import Point

LIMIT: i64 = 3


def f(p: Point, x: Tensor[f32, B]) -> f64:
    q = p.x + p.length()
    print(q, LIMIT, x.sum())
    return q
";
    e.open("a.scep", text);
    let info = e.about("semanticTokens/full", "a.scep");
    let names = "namespace type struct enum enumMember typeParameter parameter variable property function method keyword";
    let names: Vec<&str> = names.split(' ').collect();
    let lines: Vec<&str> = text.lines().collect();
    let (mut line, mut column) = (0, 0);
    let mut out = Vec::new();
    let data: Vec<usize> = serde_json::from_value(info["data"].clone()).unwrap();
    for t in data.chunks(5) {
        column = if t[0] == 0 { column + t[1] } else { t[1] };
        line += t[0];
        let word = &lines[line][column..column + t[2]];
        let marks: String = "drl"
            .chars()
            .enumerate()
            .filter(|(k, _)| t[4] >> k & 1 == 1)
            .map(|m| m.1)
            .collect();
        out.push(format!(
            "{word}:{}{}{marks}",
            names[t[3]],
            if marks.is_empty() { "" } else { "+" }
        ));
    }
    let want = "\
geo:namespace Point:struct LIMIT:variable+dr i64:type+l f:function+d p:parameter+d Point:struct \
x:parameter+d Tensor:type+l f32:type+l B:typeParameter+d f64:type+l q:variable+d p:parameter \
x:property p:parameter length:method print:function+l q:variable LIMIT:variable+r x:parameter \
sum:method+l q:variable";
    assert_eq!(out.join(" "), want);
}

#[test]
fn folding_covers_blocks_brackets_comments_and_imports() {
    let mut e = Editor::new("folding", &[("geo.scep", GEO)]);
    let text = "\
# One.
# Two.

import geo
import orb


def f():
    xs = [
        1,
        2,
    ]
    if True:
        print(xs)
    print(1)


def g():
    pass
";
    e.open("a.scep", text);
    let answer = e.about("foldingRange", "a.scep");
    let show = |r: &Value| {
        let kind = r["kind"].as_str().unwrap_or("");
        format!("{}-{}{kind}", r["startLine"], r["endLine"])
    };
    let mut got: Vec<String> = answer.as_array().unwrap().iter().map(show).collect();
    got.sort();
    assert_eq!(
        got,
        ["0-1comment", "12-13", "17-18", "3-4imports", "7-14", "8-10"]
    );
}
