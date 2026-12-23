//! Module loading and qualification (DQ-36), with in-memory files.

use std::collections::HashMap;

use scepter_syntax::ast::{ExprKind, Item, StmtKind};
use scepter_syntax::modules::{SourceMap, load_program, shown_name};
use scepter_syntax::source::Source;

/// Load `main` with the given other files (`"geo/points.scep" -> text`).
fn load(
    main: &str,
    files: &[(&str, &str)],
) -> Result<(scepter_syntax::ast::Module, SourceMap), Vec<String>> {
    let files: HashMap<String, String> = files
        .iter()
        .map(|(n, t)| (n.to_string(), t.to_string()))
        .collect();
    let mut smap = SourceMap::new(Source::new("main.scep", main));
    let reader = |path: &[String]| {
        let name = shown_name(path, "main.scep");
        files
            .get(&name)
            .map(|t| (name.clone(), t.clone()))
            .ok_or(name)
    };
    match load_program(&mut smap, &reader) {
        Ok(m) => Ok((m, smap)),
        Err(e) => Err(e
            .diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code, d.title))
            .collect()),
    }
}

fn names(m: &scepter_syntax::ast::Module) -> Vec<String> {
    m.items
        .iter()
        .map(|i| match i {
            Item::Func(f) => f.name.clone(),
            Item::Struct(s) => s.name.clone(),
            Item::Enum(e) => e.name.clone(),
            Item::Const(c) => c.name.clone(),
            Item::Import { .. } => "import".to_string(),
        })
        .collect()
}

const POINTS: &str = "struct Point:\n    x: f64\n\ndef origin() -> Point:\n    return Point(0.0)\n";

#[test]
fn a_single_file_is_unchanged() {
    let (m, smap) = load("def main():\n    pass\n", &[]).unwrap();
    assert_eq!(names(&m), ["main"]);
    assert_eq!(smap.files.len(), 1);
}

#[test]
fn imported_names_are_qualified_and_come_first() {
    let main = "import geo.points\n\ndef main():\n    p = geo.points.origin()\n";
    let (m, smap) = load(main, &[("geo/points.scep", POINTS)]).unwrap();
    assert_eq!(names(&m), ["geo.points.Point", "geo.points.origin", "main"]);
    assert_eq!(smap.files.len(), 2);
    // `geo.points.origin()` became a call of the name `geo.points.origin`.
    let Item::Func(f) = &m.items[2] else { panic!() };
    let StmtKind::Assign { value, .. } = &f.body[0].kind else {
        panic!()
    };
    let ExprKind::Call { func, .. } = &value.kind else {
        panic!()
    };
    assert_eq!(func.kind, ExprKind::Name("geo.points.origin".to_string()));
    // Inside the module, its own names are qualified too.
    let Item::Func(origin) = &m.items[1] else {
        panic!()
    };
    assert_eq!(origin.ret.as_ref().unwrap().name, "geo.points.Point");
}

#[test]
fn from_import_brings_names_in_and_locals_win() {
    let main = "from geo.points import origin\n\ndef main():\n    a = origin()\n    origin = 1\n";
    let (m, _) = load(main, &[("geo/points.scep", POINTS)]).unwrap();
    let Item::Func(f) = m.items.last().unwrap() else {
        panic!()
    };
    // `origin` is assigned in main, so it is a local there (Python's rule): not rewritten.
    let StmtKind::Assign { value, .. } = &f.body[0].kind else {
        panic!()
    };
    let ExprKind::Call { func, .. } = &value.kind else {
        panic!()
    };
    assert_eq!(func.kind, ExprKind::Name("origin".to_string()));
}

#[test]
fn spans_of_imported_files_are_shifted() {
    let main = "import geo.points\n\ndef main():\n    pass\n";
    let (m, smap) = load(main, &[("geo/points.scep", POINTS)]).unwrap();
    let Item::Struct(s) = &m.items[0] else {
        panic!()
    };
    assert_eq!(smap.for_span(s.name_span).name, "geo/points.scep");
    assert_eq!(smap.slice(s.name_span), "Point");
}

#[test]
fn expression_ids_stay_unique_across_files() {
    let main = "import geo.points\n\ndef main():\n    p = geo.points.origin()\n";
    let (m, _) = load(main, &[("geo/points.scep", POINTS)]).unwrap();
    let mut ids = Vec::new();
    scepter_syntax::ast::walk_exprs(&m, &mut |e| ids.push(e.id));
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    assert!(ids.iter().all(|i| *i < m.expr_count));
}

#[test]
fn module_errors() {
    assert_eq!(
        load("import nope\n", &[]).unwrap_err(),
        ["E0306 module `nope` not found"]
    );
    assert_eq!(
        load(
            "from geo.points import nope\n",
            &[("geo/points.scep", POINTS)]
        )
        .unwrap_err(),
        ["E0308 `nope` is not defined in module `geo.points`"]
    );
    let a = "import b\ndef fa() -> i64:\n    return 1\n";
    let b = "import a\ndef fb() -> i64:\n    return 2\n";
    assert_eq!(
        load("import a\n", &[("a.scep", a), ("b.scep", b)]).unwrap_err(),
        ["E0307 import cycle"]
    );
    assert_eq!(
        load(
            "import geo.points\ndef main():\n    print(geo.points.nope)\n",
            &[("geo/points.scep", POINTS)]
        )
        .unwrap_err(),
        ["E0308 `nope` is not defined in module `geo.points`"]
    );
}

#[test]
fn std_modules_are_shown_without_a_folder() {
    assert_eq!(
        shown_name(&["std".into(), "math".into()], "dir/main.scep"),
        "std/math.scep"
    );
    assert_eq!(
        shown_name(&["geo".into(), "p".into()], "dir/main.scep"),
        "dir/geo/p.scep"
    );
    assert_eq!(shown_name(&["geo".into()], "main.scep"), "geo.scep");
}
