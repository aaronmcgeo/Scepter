//! SIR to C11.
//!
//! The output is one C file that includes `scepter_rt.h`. Layout, in order: forward declarations of
//! the struct, list and enum types; the enum definitions; the struct definitions; the list
//! definitions (`SCT_DEFINE_LIST`); the table of source locations used by run-time errors; the
//! constants; prototypes; the value formatters used by `print` and `str`; the functions; `main`.
//!
//! Every function is a flat list of statements with one label per jump target, because that is what
//! the SIR is. The C compiler turns the gotos back into loops. The output does not depend on the
//! build mode: debug or release is chosen with `-DSCT_RELEASE` when the C file is compiled, and the
//! checked operations are macros in `scepter_rt.h` that read that flag.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use scepter_ir::profile::Weights;
use scepter_ir::{
    Block, Buffer, Builtin, Const, Func, FuncId, Inst, Ix, LocalId, Program, Suspicion, Term,
};
use scepter_sema::{Prim, Type};
use scepter_syntax::ast::{BinOp, UnOp};
use scepter_syntax::modules::SourceMap;
use scepter_syntax::source::Span;

use crate::ctypes::{Types, c_double, c_ident, c_int, c_string};

/// Options for code generation.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Emit `#line` directives so debuggers and C warnings point into the `.scep` file.
    pub debug_lines: bool,
    /// The version of the compiler, for the header comment.
    pub version: String,
    /// Count how often every block runs (`--profile`).
    pub profile: Option<scepter_ir::profile::Counting>,
    /// A module for Python: its name, and what is written about it.
    pub module: Option<(String, String)>,
    /// The functions (by number) before whose calls the program looks whether there is room on the stack: those that can call
    /// themselves, in release builds that must survive an error (modules for Python, tests). Empty: none.
    pub deep: Vec<bool>,
    /// The program goes on after an error (modules for Python, tests), and looks then for what is still in use.
    pub recovers: bool,
}

/// Generate the C program.
pub fn generate(program: &Program, source: &SourceMap, opts: &Options) -> String {
    let mut g = Gen::new(program, source, opts);
    g.tracked = g.cycle_capable();
    g.run()
}

pub(crate) struct Gen<'a> {
    pub(crate) p: &'a Program,
    src: &'a SourceMap,
    pub(crate) opts: &'a Options,
    types: Types<'a>,
    locs: Vec<Span>,
    loc_index: HashMap<(usize, usize, usize, usize), usize>,
    /// Formatter functions needed by `print` / `str`, by mangled name, in discovery order.
    fmts: BTreeMap<String, Type>,
    fmt_order: Vec<String>,
    /// The next stack slot of the function being written (one per `new on stack` site).
    stack_site: usize,
    /// Heap objects (by `heap_objects` name) that can be part of a reference cycle (P3-M4).
    tracked: HashSet<String>,
    /// The helper file of the LLVM back end: type descriptors, locations and constants are
    /// visible symbols (not `static`), so the IR can refer to them.
    pub(crate) ext: bool,
}

impl<'a> Gen<'a> {
    fn new(p: &'a Program, src: &'a SourceMap, opts: &'a Options) -> Self {
        Gen {
            p,
            src,
            opts,
            types: Types::new(p),
            locs: Vec::new(),
            loc_index: HashMap::new(),
            fmts: BTreeMap::new(),
            fmt_order: Vec::new(),
            stack_site: 0,
            tracked: HashSet::new(),
            ext: false,
        }
    }

    // ---- names ----

    /// `static SCT_UNUSED ` for a self-contained C file; nothing in the LLVM helper file.
    fn vis(&self) -> &'static str {
        if self.ext { "" } else { "static SCT_UNUSED " }
    }

    pub(crate) fn func_name(f: &Func) -> String {
        match f.name.split_once("::") {
            Some((s, m)) => format!("sct_m_{}_{m}", c_ident(s)),
            None => format!("sct_f_{}", c_ident(&f.name)),
        }
    }

    pub(crate) fn local_name(f: &Func, id: LocalId) -> String {
        let l = &f.locals[id as usize];
        if l.name.is_empty() {
            format!("t{id}")
        } else {
            format!("{}_{id}", l.name)
        }
    }

    pub(crate) fn ct(&self, ty: &Type) -> String {
        self.types.c_type(ty)
    }

    fn global_name(&self, id: u32) -> String {
        format!("sct_g_{}", c_ident(&self.p.globals[id as usize].name))
    }

    /// `&L<n>`: a reference to the location record for `span`, created on first use.
    pub(crate) fn loc(&mut self, span: Span) -> String {
        let key = (span.line, span.col, span.start, span.end);
        let n = *self.loc_index.entry(key).or_insert_with(|| {
            self.locs.push(span);
            self.locs.len() - 1
        });
        format!("&L{n}")
    }

    // ---- the whole file ----

    fn run(mut self) -> String {
        // Functions first (this discovers locations and formatters), then everything that comes
        // before them in the file.
        let mut functions = String::new();
        for (i, f) in self.p.funcs.iter().enumerate() {
            self.emit_func(&mut functions, f, i as FuncId);
        }
        let formatters = self.emit_formatters();

        let mut out = String::new();
        let _ = writeln!(
            out,
            "/* Generated by scepter {} from {}. Do not edit. */",
            self.opts.version,
            self.src.main().name
        );
        out.push_str(self.include());
        self.emit_types(&mut out);
        self.emit_locs(&mut out);
        self.emit_globals(&mut out);
        self.emit_prototypes(&mut out);
        self.emit_counters(&mut out);
        out.push_str(&formatters.0);
        out.push_str(&functions);
        out.push_str(&formatters.1);
        match &self.p.exports {
            Some(all) => out.push_str(&self.module(all)),
            None => self.emit_main(&mut out),
        }
        out
    }

    fn include(&self) -> &'static str {
        match (crate::uses_tensors(self.p), crate::uses_python(self.p)) {
            (true, true) => "#include \"sct_tensor.h\"\n#include \"sct_py.h\"\n\n",
            (true, false) => "#include \"sct_tensor.h\"\n\n",
            (false, true) => "#include \"sct_py.h\"\n\n",
            (false, false) => "#include \"scepter_rt.h\"\n\n",
        }
    }

    fn emit_types(&self, out: &mut String) {
        self.declare_kernels(out);
        let all = &self.types.all;
        let boxes = self.box_types();
        out.push_str("/* ---- types ---- */\n");
        for t in all {
            if matches!(
                t,
                Type::Struct(_) | Type::List(_) | Type::Dict(..) | Type::Set(_)
            ) || Types::is_enum_like(t)
            {
                let tag = Types::struct_tag(t);
                let _ = writeln!(out, "typedef struct {tag} {tag};");
            }
        }
        for b in &boxes {
            let tag = box_tag(b);
            let _ = writeln!(out, "typedef struct {tag} {tag};");
        }
        // Every vector type, and the mask type of each: a comparison of `vec[f32, 8]` gives
        // `vec[i32, 8]`, so that type is defined even when the program never writes it down.
        let mut vectors: Vec<(Prim, u32)> = Vec::new();
        for t in all {
            if let Type::Vec(p, n) = t {
                for lanes in [*p, p.mask()] {
                    if !vectors.contains(&(lanes, *n)) {
                        vectors.push((lanes, *n));
                    }
                }
            }
        }
        for (p, n) in &vectors {
            let (ty, lane) = (Type::Vec(*p, *n), Type::Prim(*p));
            let _ = writeln!(
                out,
                "SCT_DEFINE_VEC({}, {}, {n})",
                self.ct(&ty),
                self.ct(&lane)
            );
        }
        for (p, n) in &vectors {
            let (name, mask) = (
                self.ct(&Type::Vec(*p, *n)),
                self.ct(&Type::Vec(p.mask(), *n)),
            );
            let _ = writeln!(out, "SCT_DEFINE_VEC_CMP({name}, {mask}, {n})");
            if p.is_int() {
                let _ = writeln!(out, "SCT_DEFINE_VEC_INT({name})");
            } else {
                let fma = if *p == Prim::F32 { "fmaf" } else { "fma" };
                let lane = self.ct(&Type::Prim(*p));
                let _ = writeln!(out, "SCT_DEFINE_VEC_FLOAT({name}, {lane}, {n}, {fma})");
            }
        }
        out.push('\n');
        for e in self.types.enums_in_order() {
            self.emit_enum(out, &e);
        }
        // Structs: a heap object header, then the fields.
        for t in all {
            if let Type::Struct(name) = t
                && let Some(def) = self.p.structs.iter().find(|s| &s.name == name)
            {
                let tag = Types::struct_tag(t);
                let _ = writeln!(out, "struct {tag} {{\n    sct_obj hdr;");
                for (fname, fty) in &def.fields {
                    let _ = writeln!(out, "    {} f_{fname};", self.ct(fty));
                }
                out.push_str("};\n\n");
            }
        }
        // Boxes hold one payload of a recursive enum.
        for b in &boxes {
            let _ = writeln!(
                out,
                "struct {} {{\n    sct_obj hdr;\n    {} v;\n}};\n",
                box_tag(b),
                self.ct(b)
            );
        }
        // What each kind of heap object drops when it dies (declarations first: they refer to
        // each other).
        out.push_str("/* ---- reference counting ---- */\n");
        let objects = self.heap_objects(&boxes);
        // Drop specialization: an object with no counted children gets no drop function at all.
        for (m, body) in &objects {
            if !body.trim().is_empty() {
                let _ = writeln!(out, "static void sct_dc_{m}(sct_obj *o);");
            }
            if self.ext {
                let _ = writeln!(out, "extern const sct_type sct_t_{m};");
            } else {
                let _ = writeln!(out, "static SCT_UNUSED const sct_type sct_t_{m};");
            }
        }
        for t in all {
            if Types::is_enum_like(t) && self.heap(t) {
                let (m, ct) = (Types::mangle(t), self.ct(t));
                let _ = writeln!(out, "static SCT_UNUSED void sct_dup_{m}({ct} v);");
                let _ = writeln!(out, "static SCT_UNUSED void sct_drop_{m}({ct} v);");
            }
            if Types::is_enum_like(t) && self.visits(t) {
                let (m, ct) = (Types::mangle(t), self.ct(t));
                let _ = writeln!(
                    out,
                    "static SCT_UNUSED void sct_visit_{m}({ct} v, sct_visit fn);"
                );
            }
        }
        for (m, _) in &objects {
            if self.tracked.contains(m) {
                let _ = writeln!(out, "static void sct_ec_{m}(sct_obj *o, sct_visit fn);");
            }
        }
        let all_visitors = if self.opts.recovers {
            self.all_visitors()
        } else {
            Vec::new()
        };
        for (m, _) in &all_visitors {
            let _ = writeln!(out, "static void sct_ea_{m}(sct_obj *o, sct_visit fn);");
        }
        out.push('\n');
        for t in all {
            if let Type::List(elem) = t {
                let tag = Types::struct_tag(t);
                let m = Types::mangle(t);
                let dup = self.dup_code(elem, "(x)").unwrap_or_default();
                let _ = writeln!(out, "#define SCT_DUP_{m}(x) do {{ {dup} }} while (0)");
                let _ = writeln!(
                    out,
                    "SCT_DEFINE_LIST({tag}, {}, sct_t_{m}, SCT_DUP_{m})",
                    self.ct(elem)
                );
                let drop = self.drop_code(elem, "(x)").unwrap_or_default();
                let _ = writeln!(out, "#define SCT_DROP_{m}(x) do {{ {drop} }} while (0)");
                let _ = writeln!(
                    out,
                    "SCT_DEFINE_LIST_METHODS({tag}, {}, SCT_DUP_{m}, SCT_DROP_{m})",
                    self.ct(elem)
                );
                // `index`/`contains`/`remove` and `sort` only where the items have `==` / an order.
                let (eq, less) = match &**elem {
                    Type::Prim(Prim::Str) => (Some("SCT_EQ_STR"), Some("SCT_LESS_STR")),
                    Type::Prim(Prim::Bool) => (Some("SCT_EQ_NUM"), None),
                    t if t.is_numeric() => (Some("SCT_EQ_NUM"), Some("SCT_LESS_NUM")),
                    _ => (None, None),
                };
                if let Some(eq) = eq {
                    let _ = writeln!(out, "SCT_DEFINE_LIST_EQ({tag}, {}, {eq})", self.ct(elem));
                }
                if let Some(less) = less {
                    let _ = writeln!(
                        out,
                        "SCT_DEFINE_LIST_SORT({tag}, {}, {less})",
                        self.ct(elem)
                    );
                }
            }
        }
        out.push('\n');
        // dict[K, V] and set[T] (a set is a dict whose values are bool).
        for t in all {
            let Some((k, v)) = Self::map_kv(t) else {
                continue;
            };
            let (tag, m) = (Types::struct_tag(t), Types::mangle(t));
            let code = |c: Option<String>| c.unwrap_or_default();
            let _ = writeln!(
                out,
                "#define SCT_DUPK_{m}(x) do {{ {} }} while (0)",
                code(self.dup_code(&k, "(x)"))
            );
            let _ = writeln!(
                out,
                "#define SCT_DROPK_{m}(x) do {{ {} }} while (0)",
                code(self.drop_code(&k, "(x)"))
            );
            let _ = writeln!(
                out,
                "#define SCT_DUPV_{m}(x) do {{ {} }} while (0)",
                code(self.dup_code(&v, "(x)"))
            );
            let _ = writeln!(
                out,
                "#define SCT_DROPV_{m}(x) do {{ {} }} while (0)",
                code(self.drop_code(&v, "(x)"))
            );
            let (hash, eq) = if k == Type::Prim(Prim::Str) {
                ("SCT_HASH_STR", "SCT_EQ_STR")
            } else {
                ("SCT_HASH_INT", "SCT_EQ_NUM")
            };
            let _ = writeln!(
                out,
                "SCT_DEFINE_DICT({tag}, {}, {}, sct_t_{m}, {hash}, {eq}, SCT_DUPK_{m}, SCT_DROPK_{m}, SCT_DUPV_{m}, SCT_DROPV_{m})",
                self.ct(&k),
                self.ct(&v)
            );
        }
        out.push('\n');
        for (m, body) in &objects {
            let dc = if body.trim().is_empty() {
                "NULL".to_string()
            } else {
                let _ = writeln!(out, "static void sct_dc_{m}(sct_obj *o) {{\n{body}}}");
                format!("sct_dc_{m}")
            };
            let ec = if self.tracked.contains(m) {
                format!("sct_ec_{m}")
            } else {
                "NULL".to_string()
            };
            let _ = writeln!(
                out,
                "{}const sct_type sct_t_{m} = {{{}, {dc}, {ec}{}}};\n",
                self.vis(),
                c_string(self.type_name(m).as_bytes()),
                match all_visitors.iter().any(|(n, _)| n == m) {
                    true => format!(" SCT_EACH(sct_ea_{m})"),
                    false if self.opts.recovers => " SCT_EACH(NULL)".to_string(),
                    false => String::new(),
                }
            );
        }
        for t in all {
            if Types::is_enum_like(t) && self.heap(t) {
                self.emit_enum_rc(out, t);
            }
        }
        self.emit_cycle_visitors(out);
        if self.opts.recovers {
            self.emit_all_visitors(out, &all_visitors);
        }
    }

    /// The name shown in a leak report for a heap object kind.
    fn type_name(&self, mangled: &str) -> String {
        for t in &self.types.all {
            if Types::mangle(t) == mangled {
                return t.to_string();
            }
        }
        mangled.to_string()
    }

    /// Payload types stored through a box (recursive enums).
    fn box_types(&self) -> Vec<Type> {
        let mut out: Vec<Type> = Vec::new();
        for t in &self.types.all {
            let Some(vs) = self.types.variants(t) else {
                continue;
            };
            for (vi, (_, payload)) in vs.iter().enumerate() {
                for (pi, pty) in payload.iter().enumerate() {
                    if self.types.is_boxed(t, vi, pi) && !out.contains(pty) {
                        out.push(pty.clone());
                    }
                }
            }
        }
        out
    }

    /// Every kind of heap object (structs, lists, boxes) with the body of its drop-children
    /// function.
    /// The key and value types of a dict, or (item, bool) for a set.
    fn map_kv(t: &Type) -> Option<(Type, Type)> {
        match t {
            Type::Dict(k, v) => Some(((**k).clone(), (**v).clone())),
            Type::Set(e) => Some(((**e).clone(), Type::Prim(Prim::Bool))),
            _ => None,
        }
    }

    fn heap_objects(&self, boxes: &[Type]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for t in &self.types.all {
            match t {
                Type::Dict(..) | Type::Set(_) => {
                    let (k, v) = Self::map_kv(t).unwrap_or((Type::Error, Type::Error));
                    let tag = Types::struct_tag(t);
                    let mut body = format!("    {tag} *m = ({tag} *)o;\n");
                    body.push_str("    for (int64_t j = 0; j < m->n; j++) {\n        if (!m->e[j].live) continue;\n");
                    for (ty, f) in [(&k, "key"), (&v, "val")] {
                        if let Some(d) = self.drop_code(ty, &format!("m->e[j].{f}")) {
                            let _ = writeln!(body, "        {d}");
                        }
                    }
                    body.push_str("    }\n    free(m->e);\n    free(m->idx);\n");
                    out.push((Types::mangle(t), body));
                }
                Type::Struct(name) => {
                    let tag = Types::struct_tag(t);
                    let mut body = format!("    {tag} *p = ({tag} *)o;\n    (void)p;\n");
                    let mut drops = 0;
                    if let Some(def) = self.p.structs.iter().find(|s| &s.name == name) {
                        for (fname, fty) in &def.fields {
                            if let Some(d) = self.drop_code(fty, &format!("p->f_{fname}")) {
                                let _ = writeln!(body, "    {d}");
                                drops += 1;
                            }
                        }
                    }
                    // No counted fields: empty body, no drop function (see emit_types).
                    out.push((
                        Types::mangle(t),
                        if drops == 0 { String::new() } else { body },
                    ));
                }
                Type::List(elem) => {
                    let tag = Types::struct_tag(t);
                    let mut body = format!("    {tag} *l = ({tag} *)o;\n");
                    if let Some(d) = self.drop_code(elem, "l->data[i]") {
                        let _ =
                            writeln!(body, "    for (int64_t i = 0; i < l->len; i++) {{ {d} }}");
                    }
                    body.push_str("    free(l->data);\n");
                    out.push((Types::mangle(t), body));
                }
                _ => {}
            }
        }
        for b in boxes {
            let tag = box_tag(b);
            let mut body = format!("    {tag} *b = ({tag} *)o;\n    (void)b;\n");
            match self.drop_code(b, "b->v") {
                Some(d) => {
                    let _ = writeln!(body, "    {d}");
                }
                None => body.clear(),
            }
            out.push((format!("box_{}", Types::mangle(b)), body));
        }
        out
    }

    /// `sct_dup_<m>` and `sct_drop_<m>` for an enum-like type that holds references.
    fn emit_enum_rc(&self, out: &mut String, t: &Type) {
        let (m, ct) = (Types::mangle(t), self.ct(t));
        let variants = self.types.variants(t).unwrap_or_default();
        for (which, name) in [(true, "dup"), (false, "drop")] {
            let _ = writeln!(
                out,
                "static SCT_UNUSED void sct_{name}_{m}({ct} v) {{\n    switch (v.tag) {{"
            );
            for (vi, (_, payload)) in variants.iter().enumerate() {
                let mut lines = Vec::new();
                for (pi, pty) in payload.iter().enumerate() {
                    let slot = format!("v.u.v{vi}.f{pi}");
                    let code = if self.types.is_boxed(t, vi, pi) {
                        let cyc = self
                            .tracked
                            .contains(&format!("box_{}", Types::mangle(pty)));
                        Some(if which {
                            format!("sct_dup((sct_obj *){slot});")
                        } else if cyc {
                            format!("sct_drop_cyc((sct_obj *){slot});")
                        } else {
                            format!("sct_drop((sct_obj *){slot});")
                        })
                    } else if which {
                        self.dup_code(pty, &slot)
                    } else {
                        self.drop_code(pty, &slot)
                    };
                    lines.extend(code);
                }
                if !lines.is_empty() {
                    let _ = writeln!(out, "    case {vi}: {} break;", lines.join(" "));
                }
            }
            out.push_str("    default: break;\n    }\n}\n\n");
        }
    }

    // ---- cycles (P3-M4) ----

    /// The heap objects (by `heap_objects` name) that a value of type `ty` refers to directly,
    /// looking through enum values (`seen` stops recursive enums).
    fn objects_in(&self, ty: &Type, seen: &mut Vec<String>) -> Vec<String> {
        match ty {
            Type::Struct(_) | Type::List(_) | Type::Dict(..) | Type::Set(_) => {
                vec![Types::mangle(ty)]
            }
            _ if Types::is_enum_like(ty) => {
                let m = Types::mangle(ty);
                if seen.contains(&m) {
                    return vec![];
                }
                seen.push(m);
                let mut out = Vec::new();
                for (vi, (_, payload)) in self
                    .types
                    .variants(ty)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    for (pi, p) in payload.iter().enumerate() {
                        if self.types.is_boxed(ty, vi, pi) {
                            out.push(format!("box_{}", Types::mangle(p)));
                        } else {
                            out.extend(self.objects_in(p, seen));
                        }
                    }
                }
                out
            }
            _ => vec![],
        }
    }

    /// Every heap object kind and the types of the values it holds.
    fn object_contents(&self) -> Vec<(String, Vec<Type>)> {
        let mut out = Vec::new();
        for t in &self.types.all {
            match t {
                Type::Struct(name) => {
                    if let Some(def) = self.p.structs.iter().find(|s| &s.name == name) {
                        let tys = def.fields.iter().map(|(_, ty)| ty.clone()).collect();
                        out.push((Types::mangle(t), tys));
                    }
                }
                Type::List(e) | Type::Set(e) => out.push((Types::mangle(t), vec![(**e).clone()])),
                Type::Dict(k, v) => {
                    out.push((Types::mangle(t), vec![(**k).clone(), (**v).clone()]))
                }
                _ => {}
            }
        }
        for b in self.box_types() {
            out.push((format!("box_{}", Types::mangle(&b)), vec![b]));
        }
        out
    }

    /// The objects that can be part of a reference cycle: those on a loop of the "may refer to"
    /// graph that passes through a mutable object (a struct or a list; boxes of recursive enums are
    /// immutable, so a tree of them can never close a loop). Only these pay for cycle collection.
    fn cycle_capable(&self) -> HashSet<String> {
        let contents = self.object_contents();
        let edges: HashMap<&str, Vec<String>> = contents
            .iter()
            .map(|(n, tys)| {
                let to = tys
                    .iter()
                    .flat_map(|t| self.objects_in(t, &mut Vec::new()))
                    .collect();
                (n.as_str(), to)
            })
            .collect();
        let reach = |from: &str| -> HashSet<String> {
            let mut seen = HashSet::new();
            let mut work: Vec<String> = edges.get(from).cloned().unwrap_or_default();
            while let Some(n) = work.pop() {
                if seen.insert(n.clone()) {
                    work.extend(edges.get(n.as_str()).cloned().unwrap_or_default());
                }
            }
            seen
        };
        let reaches: HashMap<&str, HashSet<String>> = contents
            .iter()
            .map(|(n, _)| (n.as_str(), reach(n)))
            .collect();
        let mut out = HashSet::new();
        for (n, _) in &contents {
            let mine = &reaches[n.as_str()];
            if !mine.contains(n) {
                continue;
            }
            let mutable_in_loop = contents.iter().any(|(m, _)| {
                !m.starts_with("box_") && mine.contains(m) && reaches[m.as_str()].contains(n)
            });
            if mutable_in_loop {
                out.insert(n.clone());
            }
        }
        out
    }

    /// Does a value of `ty` (an enum, Option or Result) refer to a cycle-capable object?
    fn visits(&self, ty: &Type) -> bool {
        self.objects_in(ty, &mut Vec::new())
            .iter()
            .any(|o| self.tracked.contains(o))
    }

    /// A C statement calling `fn` on each cycle-capable object that `e` (of type `ty`) refers to.
    fn visit_code(&self, ty: &Type, e: &str) -> Option<String> {
        match ty {
            Type::Struct(_) | Type::List(_) | Type::Dict(..) | Type::Set(_)
                if self.tracked.contains(&Types::mangle(ty)) =>
            {
                Some(format!("fn((sct_obj *)({e}));"))
            }
            _ if Types::is_enum_like(ty) && self.visits(ty) => {
                Some(format!("sct_visit_{}({e}, fn);", Types::mangle(ty)))
            }
            _ => None,
        }
    }

    /// `sct_ec_<m>`: the children of each cycle-capable object (what the collector walks), and
    /// `sct_visit_<m>` for the enum values inside them.
    fn emit_cycle_visitors(&self, out: &mut String) {
        for t in &self.types.all {
            if !(Types::is_enum_like(t) && self.visits(t)) {
                continue;
            }
            let (m, ct) = (Types::mangle(t), self.ct(t));
            let _ = writeln!(
                out,
                "static SCT_UNUSED void sct_visit_{m}({ct} v, sct_visit fn) {{\n    switch (v.tag) {{"
            );
            for (vi, (_, payload)) in self
                .types
                .variants(t)
                .unwrap_or_default()
                .iter()
                .enumerate()
            {
                let mut lines = Vec::new();
                for (pi, pty) in payload.iter().enumerate() {
                    let slot = format!("v.u.v{vi}.f{pi}");
                    if self.types.is_boxed(t, vi, pi) {
                        if self
                            .tracked
                            .contains(&format!("box_{}", Types::mangle(pty)))
                        {
                            lines.push(format!("fn((sct_obj *){slot});"));
                        }
                    } else {
                        lines.extend(self.visit_code(pty, &slot));
                    }
                }
                if !lines.is_empty() {
                    let _ = writeln!(out, "    case {vi}: {} break;", lines.join(" "));
                }
            }
            out.push_str("    default: break;\n    }\n}\n\n");
        }
        for (m, tys) in self.object_contents() {
            if !self.tracked.contains(&m) {
                continue;
            }
            let _ = writeln!(out, "static void sct_ec_{m}(sct_obj *o, sct_visit fn) {{");
            if let Some(b) = m.strip_prefix("box_") {
                let tag = format!("sct_box_{b}");
                let _ = writeln!(out, "    {tag} *b = ({tag} *)o;");
                if let Some(v) = self.visit_code(&tys[0], "b->v") {
                    let _ = writeln!(out, "    {v}");
                }
            } else if let Some(t) = self.types.all.iter().find(|t| Types::mangle(t) == m) {
                let tag = Types::struct_tag(t);
                match t {
                    Type::Dict(..) | Type::Set(_) => {
                        let (k, v) = Self::map_kv(t).unwrap_or((Type::Error, Type::Error));
                        let _ = writeln!(out, "    {tag} *m = ({tag} *)o;");
                        let mut items = String::new();
                        for (ty, f) in [(&k, "key"), (&v, "val")] {
                            if let Some(c) = self.visit_code(ty, &format!("m->e[j].{f}")) {
                                items.push_str(&c);
                                items.push(' ');
                            }
                        }
                        let _ = writeln!(
                            out,
                            "    for (int64_t j = 0; j < m->n; j++) {{ if (m->e[j].live) {{ {items}}} }}"
                        );
                    }
                    Type::List(elem) => {
                        let _ = writeln!(out, "    {tag} *l = ({tag} *)o;");
                        if let Some(v) = self.visit_code(elem, "l->data[i]") {
                            let _ =
                                writeln!(out, "    for (int64_t i = 0; i < l->len; i++) {{ {v} }}");
                        }
                    }
                    Type::Struct(name) => {
                        let _ = writeln!(out, "    {tag} *p = ({tag} *)o;\n    (void)p;");
                        if let Some(def) = self.p.structs.iter().find(|s| &s.name == name) {
                            for (fname, fty) in &def.fields {
                                if let Some(v) = self.visit_code(fty, &format!("p->f_{fname}")) {
                                    let _ = writeln!(out, "    {v}");
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            out.push_str("}\n\n");
        }
    }

    // ---- what is in use after an error (sct_call_end) ----

    /// A C statement calling `fn` on every object that `e` (of type `ty`) has a reference to.
    fn visit_all_code(&self, ty: &Type, e: &str) -> Option<String> {
        match ty {
            Type::Prim(Prim::Str) => Some(format!("fn(({e}).owner);")),
            Type::Prim(Prim::Py)
            | Type::List(_)
            | Type::Struct(_)
            | Type::Dict(..)
            | Type::Set(_)
            | Type::Tensor { .. } => Some(format!("fn((sct_obj *)({e}));")),
            _ if Types::is_enum_like(ty) && self.heap(ty) => {
                Some(format!("sct_all_{}({e}, fn);", Types::mangle(ty)))
            }
            _ => None,
        }
    }

    /// The bodies of `sct_ea_<m>`, for every kind of object that has references.
    fn all_visitors(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (m, tys) in self.object_contents() {
            let mut body = String::new();
            if let Some(b) = m.strip_prefix("box_") {
                if let Some(v) = self.visit_all_code(&tys[0], &format!("((sct_box_{b} *)o)->v")) {
                    let _ = writeln!(body, "    {v}");
                }
            } else if let Some(t) = self.types.all.iter().find(|t| Types::mangle(t) == m) {
                let tag = Types::struct_tag(t);
                match t {
                    Type::Dict(..) | Type::Set(_) => {
                        let (k, v) = Self::map_kv(t).unwrap_or((Type::Error, Type::Error));
                        let items: Vec<String> = [(&k, "key"), (&v, "val")]
                            .into_iter()
                            .filter_map(|(ty, f)| self.visit_all_code(ty, &format!("m->e[j].{f}")))
                            .collect();
                        if !items.is_empty() {
                            let _ = writeln!(
                                body,
                                "    {tag} *m = ({tag} *)o;\n    for (int64_t j = 0; j < m->n; j++) {{ if (m->e[j].live) {{ {} }} }}",
                                items.join(" ")
                            );
                        }
                    }
                    Type::List(elem) => {
                        if let Some(v) = self.visit_all_code(elem, "l->data[i]") {
                            let _ = writeln!(
                                body,
                                "    {tag} *l = ({tag} *)o;\n    for (int64_t i = 0; i < l->len; i++) {{ {v} }}"
                            );
                        }
                    }
                    Type::Struct(name) => {
                        let def = self.p.structs.iter().find(|s| &s.name == name);
                        for (fname, fty) in def.map_or(&[][..], |d| &d.fields[..]) {
                            let field = format!("(({tag} *)o)->f_{fname}");
                            if let Some(v) = self.visit_all_code(fty, &field) {
                                let _ = writeln!(body, "    {v}");
                            }
                        }
                    }
                    _ => {}
                }
            }
            if !body.is_empty() {
                out.push((m, body));
            }
        }
        out
    }

    fn emit_all_visitors(&self, out: &mut String, visitors: &[(String, String)]) {
        let enums: Vec<&Type> = self
            .types
            .all
            .iter()
            .filter(|t| Types::is_enum_like(t) && self.heap(t))
            .collect();
        for t in &enums {
            let (m, ct) = (Types::mangle(t), self.ct(t));
            let _ = writeln!(
                out,
                "static SCT_UNUSED void sct_all_{m}({ct} v, sct_visit fn);"
            );
        }
        for t in &enums {
            let (m, ct) = (Types::mangle(t), self.ct(t));
            let _ = writeln!(
                out,
                "static SCT_UNUSED void sct_all_{m}({ct} v, sct_visit fn) {{\n    switch (v.tag) {{"
            );
            let variants = self.types.variants(t).unwrap_or_default();
            for (vi, (_, payload)) in variants.iter().enumerate() {
                let lines: Vec<String> = payload
                    .iter()
                    .enumerate()
                    .filter_map(|(pi, pty)| {
                        let slot = format!("v.u.v{vi}.f{pi}");
                        if self.types.is_boxed(t, vi, pi) {
                            Some(format!("fn((sct_obj *){slot});"))
                        } else {
                            self.visit_all_code(pty, &slot)
                        }
                    })
                    .collect();
                if !lines.is_empty() {
                    let _ = writeln!(out, "    case {vi}: {} break;", lines.join(" "));
                }
            }
            out.push_str("    default: break;\n    }\n}\n");
        }
        for (m, body) in visitors {
            let _ = writeln!(
                out,
                "static void sct_ea_{m}(sct_obj *o, sct_visit fn) {{\n{body}}}"
            );
        }
        out.push('\n');
    }

    fn heap(&self, ty: &Type) -> bool {
        scepter_ir::needs_rc(ty, self.p)
    }

    /// A C statement adding a reference held by `e` (of type `ty`), or None for plain values.
    fn dup_code(&self, ty: &Type, e: &str) -> Option<String> {
        match ty {
            Type::Prim(Prim::Str) => Some(format!("sct_str_dup({e});")),
            Type::Prim(Prim::Py)
            | Type::List(_)
            | Type::Struct(_)
            | Type::Dict(..)
            | Type::Set(_)
            | Type::Tensor { .. } => Some(format!("sct_dup((sct_obj *)({e}));")),
            _ if Types::is_enum_like(ty) && self.heap(ty) => {
                Some(format!("sct_dup_{}({e});", Types::mangle(ty)))
            }
            _ => None,
        }
    }

    /// A C statement giving up a reference held by `e`, or None for plain values.
    fn drop_code(&self, ty: &Type, e: &str) -> Option<String> {
        match ty {
            Type::Prim(Prim::Str) => Some(format!("sct_str_drop({e});")),
            // A cycle-capable object that survives a drop may be the root of a garbage cycle.
            Type::List(_) | Type::Struct(_) | Type::Dict(..) | Type::Set(_)
                if self.tracked.contains(&Types::mangle(ty)) =>
            {
                Some(format!("sct_drop_cyc((sct_obj *)({e}));"))
            }
            Type::Prim(Prim::Py)
            | Type::List(_)
            | Type::Struct(_)
            | Type::Dict(..)
            | Type::Set(_)
            | Type::Tensor { .. } => Some(format!("sct_drop((sct_obj *)({e}));")),
            _ if Types::is_enum_like(ty) && self.heap(ty) => {
                Some(format!("sct_drop_{}({e});", Types::mangle(ty)))
            }
            _ => None,
        }
    }

    /// The empty value of a type, as a C expression.
    fn zero_expr(&self, ty: &Type) -> String {
        match self.types.zero(ty) {
            "{0}" => format!("({}){{0}}", self.ct(ty)),
            z => z.to_string(),
        }
    }

    fn emit_enum(&self, out: &mut String, ty: &Type) {
        let tag = Types::struct_tag(ty);
        let Some(variants) = self.types.variants(ty) else {
            return;
        };
        let _ = writeln!(out, "struct {tag} {{");
        out.push_str("    int32_t tag;\n");
        if variants.iter().any(|(_, p)| !p.is_empty()) {
            out.push_str("    union {\n");
            for (vi, (vname, payload)) in variants.iter().enumerate() {
                if payload.is_empty() {
                    continue;
                }
                let _ = writeln!(out, "        struct {{ /* {vname} */");
                for (pi, pty) in payload.iter().enumerate() {
                    let field = if self.types.is_boxed(ty, vi, pi) {
                        format!("{} *", box_tag(pty))
                    } else {
                        self.ct(pty)
                    };
                    let _ = writeln!(out, "            {field} f{pi};");
                }
                let _ = writeln!(out, "        }} v{vi};");
            }
            out.push_str("    } u;\n");
        }
        out.push_str("};\n\n");
    }

    fn emit_locs(&self, out: &mut String) {
        out.push_str("/* ---- where run-time errors point ---- */\n");
        for (i, span) in self.locs.iter().enumerate() {
            let file = self.src.for_span(*span);
            let text = file.line_text(span.line);
            let chars = text.chars().count();
            let room = chars.saturating_sub(span.col.saturating_sub(1));
            let width = span.end.saturating_sub(span.start).min(room).max(1);
            let _ = writeln!(
                out,
                "{}const sct_loc L{i} = {{{}, {}, {}, {width}, {}}};",
                self.vis(),
                c_string(file.name.as_bytes()),
                span.line,
                span.col,
                c_string(text.as_bytes())
            );
        }
        out.push('\n');
    }

    fn emit_globals(&mut self, out: &mut String) {
        out.push_str("/* ---- constants ---- */\n");
        for g in &self.p.globals {
            let name = format!("sct_g_{}", c_ident(&g.name));
            let ct = self.ct(&g.ty);
            match &g.literal {
                Some(c) => {
                    let lit = self.const_expr(c, &g.ty);
                    let _ = writeln!(out, "{}const {ct} {name} = {lit};", self.vis());
                }
                None => {
                    let _ = writeln!(out, "{}{ct} {name};", self.vis());
                }
            }
        }
        out.push('\n');
    }

    fn signature(&self, f: &Func) -> String {
        let ret = if f.ret.is_none() {
            "void".to_string()
        } else {
            self.ct(&f.ret)
        };
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| format!("{} {}", self.ct(f.ty(*p)), Self::local_name(f, *p)))
            .collect();
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        format!("static SCT_UNUSED {ret} {}({params})", Self::func_name(f))
    }

    fn emit_prototypes(&self, out: &mut String) {
        out.push_str("/* ---- prototypes ---- */\n");
        for f in &self.p.funcs {
            let _ = writeln!(out, "{};", self.signature(f));
        }
        out.push('\n');
        // A `par for` body runs on the pool through a trampoline that takes its bounds and a
        // pointer to each captured local of the caller (which waits until the loop is done).
        for f in self.p.funcs.iter().filter(|f| f.par_body) {
            let bound = self.ct(f.ty(f.params[0]));
            let mut args = vec![format!("({bound})lo"), format!("({bound})hi")];
            for (k, p) in f.params[2..].iter().enumerate() {
                args.push(format!("*({} *)env[{k}]", self.ct(f.ty(*p))));
            }
            let _ = writeln!(
                out,
                "static SCT_UNUSED void sct_pt_{}(void *const *env, int64_t lo, int64_t hi) {{\n    (void)env;\n    {}({});\n}}\n",
                c_ident(&f.name),
                Self::func_name(f),
                args.join(", ")
            );
        }
    }

    /// The counters of a program that counts, in front of the functions.
    fn emit_counters(&self, out: &mut String) {
        if self.opts.profile.is_some() {
            let _ = writeln!(
                out,
                "static uint64_t sct_counts[{}];\n",
                self.p.counters().max(1)
            );
        }
    }

    fn emit_main(&self, out: &mut String) {
        out.push_str(
            "int main(int argc, char **argv) {\n    sct_rt_init(argc, argv);\n    sct_depth = 1; /* `main` is the first call */\n",
        );
        if let Some(p) = &self.opts.profile {
            let line = |l: &str| format!("        {}", c_string(format!("{l}\n").as_bytes()));
            let mut names: Vec<String> = p.names.lines().map(line).collect();
            if names.is_empty() {
                names.push("        \"\"".to_string());
            }
            let _ = writeln!(
                out,
                "    sct_profile_start(\n{},\n        {}, sct_counts);",
                names.join("\n"),
                c_string(p.file.as_bytes())
            );
        }
        if let Some(init) = self.p.init {
            let _ = writeln!(
                out,
                "    {}();",
                Self::func_name(&self.p.funcs[init as usize])
            );
        }
        let main = &self.p.funcs[self.p.main as usize];
        let _ = writeln!(out, "    {}();", Self::func_name(main));
        // Constants hold references too: give them back, then check for leaks (debug builds).
        for (i, g) in self.p.globals.iter().enumerate() {
            if g.literal.is_none()
                && let Some(d) = self.drop_code(&g.ty, &self.global_name(i as u32))
            {
                let _ = writeln!(out, "    {d}");
            }
        }
        out.push_str("    sct_rt_exit();\n    return 0;\n}\n");
    }

    // ---- constants ----

    /// A C expression for a constant of type `ty`.
    fn const_expr(&self, c: &Const, ty: &Type) -> String {
        match (c, ty.prim()) {
            (Const::Int(v), Some(p)) if p.is_float() => self.float_lit(*v as f64, p),
            (Const::Int(v), _) => c_int(*v, ty),
            (Const::Float(v), Some(p)) => self.float_lit(*v, p),
            (Const::Float(v), None) => c_double(*v),
            (Const::Bool(b), _) => b.to_string(),
            (Const::Str(s), _) => format!("SCT_STR({}, {})", c_string(s.as_bytes()), s.len()),
            (Const::None, _) => "0".to_string(),
            (Const::Empty, _) => format!("({}){{0}}", self.types.c_type(ty)),
        }
    }

    fn float_lit(&self, v: f64, p: Prim) -> String {
        if p == Prim::F32 {
            format!("((float){})", c_double(f64::from(v as f32)))
        } else {
            c_double(v)
        }
    }

    // ---- functions ----

    fn emit_func(&mut self, out: &mut String, f: &Func, _id: FuncId) {
        let start = out.len();
        if self.opts.debug_lines && f.span.line > 0 {
            let _ = writeln!(
                out,
                "#line {} {}",
                f.span.line,
                c_string(self.src.for_span(f.span).name.as_bytes())
            );
        }
        let _ = writeln!(out, "{} {{", self.signature(f));

        // The blocks that some jump goes to need a label (an unused label is a warning).
        let mut targets = vec![false; f.blocks.len()];
        for b in &f.blocks {
            for s in scepter_ir::validate::successors(&b.term) {
                targets[s as usize] = true;
            }
        }
        let param_set: Vec<LocalId> = f.params.clone();
        for (i, l) in f.locals.iter().enumerate() {
            let id = i as LocalId;
            if !param_set.contains(&id) {
                let _ = writeln!(
                    out,
                    "    {} {} = {};",
                    self.ct(&l.ty),
                    Self::local_name(f, id),
                    self.types.zero(&l.ty)
                );
            }
        }
        // One stack slot per `new on stack` site; escape analysis guarantees the object in a slot
        // is dead before its site runs again (rc_opt.rs, `mark_stack`).
        self.stack_site = 0;
        let mut slot = 0;
        for b in &f.blocks {
            for inst in &b.insts {
                if let Inst::NewStruct {
                    dst,
                    on_stack: true,
                    ..
                } = inst
                {
                    let tag = Types::struct_tag(f.ty(*dst));
                    let _ = writeln!(out, "    {tag} sct_slot_{slot};");
                    slot += 1;
                }
            }
        }
        // Mark every local as used: some are only read by instructions the C does not need (a loop
        // step that is the constant 1), and an unread local is a warning (and the build is -Werror).
        let mut line = String::from("   ");
        for i in 0..f.locals.len() {
            let item = format!(" (void){};", Self::local_name(f, i as LocalId));
            if line.len() + item.len() > 96 {
                let _ = writeln!(out, "{line}");
                line = String::from("   ");
            }
            line.push_str(&item);
        }
        if line.len() > 3 {
            let _ = writeln!(out, "{line}");
        }

        let single_consts = single_def_consts(f);
        let weights = Weights::new(self.p, f);
        let mut kernels = String::new();
        for (bi, block) in f.blocks.iter().enumerate() {
            if let Some(k) = f
                .fast_loops
                .iter()
                .position(|l| l.blocks.contains(&(bi as u32)))
            {
                if f.fast_loops[k].blocks[0] == bi as u32 {
                    let _ = writeln!(out, "b{bi}:;");
                    let (kernel, call) = self.fast_loop(f, k, &single_consts);
                    kernels.push_str(&kernel);
                    out.push_str(&call);
                }
                continue;
            }
            if targets[bi] {
                let _ = writeln!(out, "b{bi}:;");
            }
            if let Some(line) = self.counter(block) {
                let _ = writeln!(out, "    {line}");
            }
            for inst in &block.insts {
                for line in self.emit_inst(f, inst, &single_consts) {
                    let _ = writeln!(out, "    {line}");
                }
            }
            for line in self.emit_term(f, bi, weights.as_ref()) {
                let _ = writeln!(out, "    {line}");
            }
        }
        out.push_str("}\n\n");
        out.insert_str(start, &kernels);
    }

    /// A fast loop (`scepter_ir::loops`) as a function of its own: only a parameter can carry a
    /// `restrict` that C compilers use, and the loop's guard proved that the buffers are disjoint.
    /// Returns the function, and the call with the jumps to where the loop leaves to.
    fn fast_loop(
        &mut self,
        f: &Func,
        k: usize,
        consts: &HashMap<LocalId, Const>,
    ) -> (String, String) {
        let l = &f.fast_loops[k];
        let mut used: Vec<LocalId> = Vec::new();
        let mut assigned: Vec<LocalId> = Vec::new();
        let mut exits: Vec<u32> = Vec::new();
        for b in &l.blocks {
            let block = &f.blocks[*b as usize];
            for i in &block.insts {
                assigned.extend(scepter_ir::validate::def(i));
                used.extend(scepter_ir::validate::uses(i));
                if let Inst::Forget { src } = i {
                    assigned.push(*src);
                }
            }
            used.extend(scepter_ir::validate::term_uses(&block.term));
            exits.extend(
                scepter_ir::validate::successors(&block.term)
                    .iter()
                    .filter(|s| !l.blocks.contains(s)),
            );
        }
        used.extend(&assigned);
        for v in [&mut used, &mut assigned] {
            v.sort_unstable();
            v.dedup();
        }
        exits.sort_unstable();
        exits.dedup();
        let name = format!("{}_loop{k}", Self::func_name(f));
        let (mut params, mut args) = (Vec::new(), Vec::new());
        let (mut before, mut after) = (String::new(), String::new());
        for v in &used {
            let (ct, n) = (self.ct(f.ty(*v)), Self::local_name(f, *v));
            if assigned.contains(v) {
                params.push(format!("{ct} *p_{n}"));
                args.push(format!("&{n}"));
                let _ = writeln!(before, "    {ct} {n} = *p_{n};");
                let _ = writeln!(after, "    *p_{n} = {n};");
            } else {
                params.push(format!("{ct} {n}"));
                args.push(n.clone());
            }
            let _ = writeln!(before, "    (void){n};");
        }
        for (i, b) in l.buffers.iter().enumerate() {
            let constant = if b.written { "" } else { "const " };
            params.push(format!(
                "{constant}{} *restrict sct_buf{}",
                self.ct(&b.elem),
                l.first_buffer as usize + i
            ));
            let list = Self::local_name(f, b.list);
            args.push(match &b.row {
                None => format!("{list}->data"),
                Some(r) => {
                    let r = ix_expr(r, "0", &|v| Self::local_name(f, *v));
                    format!("{list}->data[{r}]->data")
                }
            });
        }
        let mut kernel = format!(
            "/* the loop at b{} without bounds checks; its guard proved the buffers disjoint */\nstatic inline int {name}({}) {{\n{before}    int sct_exit = 0;\n    goto b{};\n",
            l.blocks[0],
            params.join(", "),
            l.blocks[0]
        );
        for b in &l.blocks {
            let _ = writeln!(kernel, "b{b}:;");
            if let Some(line) = self.counter(&f.blocks[*b as usize]) {
                let _ = writeln!(kernel, "    {line}");
            }
            for i in &f.blocks[*b as usize].insts {
                for line in self.emit_inst(f, i, consts) {
                    let _ = writeln!(kernel, "    {line}");
                }
            }
            for line in self.emit_term(f, *b as usize, None) {
                let _ = writeln!(kernel, "    {line}");
            }
        }
        let mut call = format!("    switch ({name}({})) {{\n", args.join(", "));
        for (i, e) in exits.iter().enumerate() {
            let _ = writeln!(
                kernel,
                "b{e}: SCT_UNUSED;\n    sct_exit = {i};\n    goto done;"
            );
            let case = if i + 1 == exits.len() {
                "default".to_string()
            } else {
                format!("case {i}")
            };
            let _ = writeln!(call, "    {case}: goto b{e};");
        }
        call.push_str("    }\n");
        let _ = writeln!(kernel, "done:\n{after}    return sct_exit;\n}}\n");
        (kernel, call)
    }

    /// In a program that counts: this block runs once more.
    fn counter(&self, block: &Block) -> Option<String> {
        let id = block.origin.filter(|_| self.opts.profile.is_some())?;
        Some(format!("sct_counts[{id}]++;"))
    }

    /// `weights`: how often the ways out were taken in the profile.
    fn emit_term(&mut self, f: &Func, b: usize, weights: Option<&Weights>) -> Vec<String> {
        let n = |l: &LocalId| Self::local_name(f, *l);
        let term = &f.blocks[b].term;
        let ways = weights.and_then(|w| w.out_of(b));
        let test = |cond: &LocalId| match ways.as_deref() {
            Some([yes, no]) if yes / 8 > *no => format!("SCT_LIKELY({})", n(cond)),
            Some([yes, no]) if no / 8 > *yes => format!("SCT_UNLIKELY({})", n(cond)),
            _ => n(cond),
        };
        match term {
            Term::Jump(b) => vec![format!("goto b{b};")],
            Term::Branch {
                cond,
                then_block,
                else_block,
            } => vec![
                format!("if ({}) goto b{then_block};", test(cond)),
                format!("goto b{else_block};"),
            ],
            Term::Switch {
                value,
                cases,
                default,
            } => {
                let mut v = vec![format!("switch ({}) {{", n(value))];
                for (k, b) in cases {
                    v.push(format!("case {k}: goto b{b};"));
                }
                v.push(format!("default: goto b{default};"));
                v.push("}".to_string());
                v
            }
            Term::Return(None) => vec!["return;".to_string()],
            Term::Return(Some(v)) => {
                if f.ret.is_none() {
                    vec!["return;".to_string()]
                } else {
                    vec![format!("return {};", n(v))]
                }
            }
            Term::Trap {
                code,
                title,
                label,
                loc,
            } => {
                let l = self.loc(*loc);
                vec![format!(
                    "sct_panic({}, {}, {l}, {});",
                    c_string(code.as_bytes()),
                    c_string(title.as_bytes()),
                    c_string(label.as_bytes())
                )]
            }
            Term::Unreachable => vec!["sct_unreachable();".to_string()],
        }
    }

    fn emit_inst(
        &mut self,
        f: &Func,
        inst: &Inst,
        consts: &HashMap<LocalId, Const>,
    ) -> Vec<String> {
        let n = |l: &LocalId| Self::local_name(f, *l);
        let ty = |l: &LocalId| f.ty(*l).clone();
        match inst {
            Inst::Const { dst, value } => {
                vec![format!(
                    "{} = {};",
                    n(dst),
                    self.const_expr(value, f.ty(*dst))
                )]
            }
            Inst::Copy { dst, src } => vec![format!("{} = {};", n(dst), n(src))],
            Inst::Unary { dst, op, src, loc } => {
                let t = ty(src);
                let rhs = match (op, t.prim()) {
                    (UnOp::Not, _) => format!("!{}", n(src)),
                    (UnOp::BitNot, _) => format!("({})~{}", self.ct(&t), n(src)),
                    (UnOp::Neg, Some(p)) if p.is_float() => format!("-{}", n(src)),
                    (UnOp::Neg, Some(p)) => {
                        let l = self.loc(*loc);
                        format!("sct_neg_{}({}, {l})", p.name(), n(src))
                    }
                    (UnOp::Neg, None) => format!("-{}", n(src)),
                };
                vec![format!("{} = {rhs};", n(dst))]
            }
            Inst::Binary {
                dst,
                op,
                lhs,
                rhs,
                loc,
            } => {
                let e = self.binary_expr(f, *op, *lhs, *rhs, *loc);
                vec![format!("{} = {e};", n(dst))]
            }
            Inst::Wrapping {
                dst,
                op,
                lhs,
                rhs,
                small,
            } => {
                let how = match op {
                    BinOp::Add => "ADD",
                    BinOp::Sub => "SUB",
                    _ if *small => "MUL_SMALL",
                    _ => "MUL",
                };
                let p = Types::mangle(f.ty(*dst));
                vec![format!(
                    "{} = SCT_WRAP_{how}({p}, {}, {});",
                    n(dst),
                    n(lhs),
                    n(rhs)
                )]
            }
            Inst::Suspect {
                marks,
                how,
                lhs,
                rhs,
            } => {
                let how = match how {
                    Suspicion::Add => "add",
                    Suspicion::Sub => "sub",
                    Suspicion::Mul => "mul",
                    Suspicion::Size => "size",
                };
                let (m, p) = (n(marks), Types::mangle(f.ty(*lhs)));
                let other = if how == "size" {
                    String::new()
                } else {
                    format!(", {}", n(rhs))
                };
                vec![format!("{m} |= sct_may_{how}_{p}({}{other});", n(lhs))]
            }
            Inst::IndexFits {
                dst,
                cur,
                stop,
                all,
            } => {
                let wide = |l: &LocalId| format!("(sct_i128){}", n(l));
                let mut tests = Vec::new();
                for x in all {
                    for at in ["sct_lo", "sct_hi"] {
                        tests.push(format!("SCT_FITS_I64({})", ix_expr(x, at, &wide)));
                    }
                }
                vec![
                    format!(
                        "{{ sct_i128 sct_lo = {}, sct_hi = (sct_i128){} - 1; (void)sct_lo; (void)sct_hi;",
                        n(cur),
                        n(stop)
                    ),
                    format!("  {} = {}; }}", n(dst), tests.join(" && ")),
                ]
            }
            Inst::PieceEnd {
                dst,
                cur,
                stop,
                most,
            } => vec![format!(
                "{} = sct_piece_end({}, {}, {most});",
                n(dst),
                n(cur),
                n(stop)
            )],
            Inst::SumFits {
                dst,
                start,
                sizes,
                from,
                to,
                down,
            } => vec![format!(
                "{} = sct_sum_fits_{}({}, {}, {}, {}, {});",
                n(dst),
                Types::mangle(f.ty(*start)),
                n(start),
                n(sizes),
                n(from),
                n(to),
                u8::from(*down)
            )],
            Inst::Convert {
                dst,
                src,
                name,
                loc,
            } => {
                let e = self.convert_expr(f, *dst, *src, name, *loc);
                vec![format!("{} = {e};", n(dst))]
            }
            Inst::Builtin {
                dst,
                which,
                args,
                loc,
            } => self.builtin(f, *dst, *which, args, *loc),
            Inst::Tensor { .. } => self.tensor_op(f, inst),
            Inst::Py { .. } => self.python_op(f, inst),
            Inst::TensorUpdate { .. } => self.tensor_update(f, inst),
            Inst::Kernel { .. } => self.kernel_call(f, inst),
            Inst::Vec { dst, op, args, loc } => {
                let l = self.loc(*loc);
                let d = dst.as_ref().map(n).unwrap_or_default();
                let a = |k: usize| n(&args[k]);
                let lanes = |l: &LocalId| match f.ty(*l) {
                    Type::Vec(_, n) => *n,
                    _ => 0,
                };
                match (*op, dst) {
                    ("load", Some(v)) => vec![
                        format!(
                            "SCT_CHECK_SPAN({}, {}, {}->len, {l});",
                            a(1),
                            lanes(v),
                            a(0)
                        ),
                        format!("memcpy(&{d}, {}->data + {}, sizeof {d});", a(0), a(1)),
                    ],
                    ("store", _) => vec![
                        format!(
                            "SCT_CHECK_SPAN({}, {}, {}->len, {l});",
                            a(1),
                            lanes(&args[2]),
                            a(0)
                        ),
                        format!(
                            "memcpy({}->data + {}, &{}, sizeof {});",
                            a(0),
                            a(1),
                            a(2),
                            a(2)
                        ),
                    ],
                    ("fill", Some(v)) => {
                        vec![format!("{d} = {}_fill({});", self.ct(f.ty(*v)), a(0))]
                    }
                    ("sum" | "max" | "min", _) => {
                        vec![format!("{d} = {}_{op}({});", self.ct(f.ty(args[0])), a(0))]
                    }
                    ("fma", Some(v)) => vec![format!(
                        "{d} = {}_fma({}, {}, {});",
                        self.ct(f.ty(*v)),
                        a(0),
                        a(1),
                        a(2)
                    )],
                    // The mask comes first, so the vector type is that of the values.
                    ("select", Some(v)) => vec![format!(
                        "{d} = {}_select({}, {}, {});",
                        self.ct(f.ty(*v)),
                        a(0),
                        a(1),
                        a(2)
                    )],
                    _ => vec![
                        format!("SCT_CHECK_INDEX({}, {}, {l});", a(1), lanes(&args[0])),
                        format!("{d} = {}.v[{}];", a(0), a(1)),
                    ],
                }
            }
            Inst::Call {
                dst,
                func,
                args,
                loc,
            } => {
                let callee = &self.p.funcs[*func as usize];
                if callee.par_body {
                    let caps: Vec<String> =
                        args[2..].iter().map(|a| format!("&{}", n(a))).collect();
                    let env = if caps.is_empty() {
                        "0".to_string()
                    } else {
                        caps.join(", ")
                    };
                    let run = callee.runs.with();
                    return vec![format!(
                        "{{ void *sct_env[] = {{{env}}}; {run}(sct_pt_{}, sct_env, (int64_t){}, (int64_t){}); }}",
                        c_ident(&callee.name),
                        n(&args[0]),
                        n(&args[1])
                    )];
                }
                let l = self.loc(*loc);
                let a: Vec<String> = args.iter().map(&n).collect();
                let call = format!("{}({})", Self::func_name(callee), a.join(", "));
                let mut v = vec![format!("SCT_CALL_ENTER({l});")];
                if self.opts.deep.get(*func as usize) == Some(&true) {
                    v.push(format!("SCT_CALL_DEEP({l});"));
                }
                match dst {
                    Some(d) if !callee.ret.is_none() => v.push(format!("{} = {call};", n(d))),
                    Some(d) => {
                        v.push(format!("{call};"));
                        v.push(format!("{} = 0;", n(d)));
                    }
                    None => v.push(format!("{call};")),
                }
                v.push("SCT_CALL_EXIT();".to_string());
                v
            }
            Inst::NewStruct {
                dst,
                fields,
                on_stack,
            } => {
                let t = ty(dst);
                let Type::Struct(sname) = &t else {
                    return vec![];
                };
                let def = self.p.structs.iter().find(|s| &s.name == sname);
                let tag = Types::struct_tag(&t);
                let m = Types::mangle(&t);
                let mut v = vec![if *on_stack {
                    let slot = self.stack_site;
                    self.stack_site += 1;
                    format!(
                        "{d} = &sct_slot_{slot}; sct_init_stack(&{d}->hdr, &sct_t_{m});",
                        d = n(dst)
                    )
                } else {
                    format!(
                        "{} = ({tag} *)sct_new(sizeof({tag}), &sct_t_{m}, __func__);",
                        n(dst)
                    )
                }];
                if let Some(def) = def {
                    for ((fname, _), val) in def.fields.iter().zip(fields) {
                        v.push(format!("{}->f_{fname} = {};", n(dst), n(val)));
                    }
                }
                v
            }
            Inst::GetField { dst, obj, field } => {
                let fname = self.field_name(&ty(obj), *field);
                vec![format!("{} = {}->f_{fname};", n(dst), n(obj))]
            }
            Inst::SetField { obj, field, value } => {
                let fname = self.field_name(&ty(obj), *field);
                let vt = ty(value);
                match self.drop_code(&vt, "sct_old") {
                    // store first, then drop the old value (it may be the same object)
                    Some(drop) => vec![format!(
                        "{{ {} sct_old = {}->f_{fname}; {}->f_{fname} = {}; {drop} }}",
                        self.ct(&vt),
                        n(obj),
                        n(obj),
                        n(value)
                    )],
                    None => vec![format!("{}->f_{fname} = {};", n(obj), n(value))],
                }
            }
            Inst::NewList { dst, elems } => {
                let tag = Types::struct_tag(&ty(dst));
                let mut v = vec![format!(
                    "{} = {tag}_new({}, __func__);",
                    n(dst),
                    elems.len()
                )];
                for (i, e) in elems.iter().enumerate() {
                    v.push(format!("{}->data[{i}] = {};", n(dst), n(e)));
                }
                v
            }
            Inst::ListGet {
                dst,
                list,
                index,
                loc,
            } => {
                let l = self.loc(*loc);
                vec![
                    format!("SCT_CHECK_INDEX({}, {}->len, {l});", n(index), n(list)),
                    format!("{} = {}->data[{}];", n(dst), n(list), n(index)),
                ]
            }
            Inst::ListSet {
                list,
                index,
                value,
                loc,
            } => {
                let l = self.loc(*loc);
                let vt = ty(value);
                let store = match self.drop_code(&vt, "sct_old") {
                    Some(drop) => format!(
                        "{{ {} sct_old = {}->data[{}]; {}->data[{}] = {}; {drop} }}",
                        self.ct(&vt),
                        n(list),
                        n(index),
                        n(list),
                        n(index),
                        n(value)
                    ),
                    None => format!("{}->data[{}] = {};", n(list), n(index), n(value)),
                };
                vec![
                    format!("SCT_CHECK_INDEX({}, {}->len, {l});", n(index), n(list)),
                    store,
                ]
            }
            Inst::ListAppend { list, value } => {
                let tag = Types::struct_tag(&ty(list));
                vec![format!("{tag}_append({}, {});", n(list), n(value))]
            }
            Inst::ListCopy { dst, list } => {
                let tag = Types::struct_tag(&ty(list));
                vec![format!("{} = {tag}_copy({}, __func__);", n(dst), n(list))]
            }
            Inst::ListGetUnchecked {
                dst,
                list,
                index,
                buffer,
            } => vec![match buffer {
                Some(b) if !self.ext => format!("{} = sct_buf{b}[{}];", n(dst), n(index)),
                _ => format!("{} = {}->data[{}];", n(dst), n(list), n(index)),
            }],
            Inst::ListSetUnchecked {
                list,
                index,
                value,
                buffer,
            } => vec![if self.ext {
                format!("{}->data[{}] = {};", n(list), n(index), n(value))
            } else {
                format!("sct_buf{buffer}[{}] = {};", n(index), n(value))
            }],
            Inst::LoopGuard {
                dst,
                cur,
                stop,
                accesses,
                distinct,
            } => {
                let wide = |l: &LocalId| format!("(sct_i128){}", n(l));
                let within = |e: String, l: &str| format!("SCT_WITHIN({e}, {l}->len)");
                let mut tests = Vec::new();
                for a in accesses {
                    let mut list = n(&a.list);
                    if let Some(r) = &a.row {
                        let r = ix_expr(r, "0", &wide);
                        tests.push(within(r.clone(), &list));
                        list = format!("{list}->data[(int64_t)({r})]");
                    }
                    tests.push(within(ix_expr(&a.index, "sct_lo", &wide), &list));
                    if a.index.has_var() {
                        tests.push(within(ix_expr(&a.index, "sct_hi", &wide), &list));
                    }
                }
                for (a, b) in distinct {
                    let object = |b: &Buffer| match &b.row {
                        None => n(&b.list),
                        Some(r) => format!(
                            "{}->data[(int64_t)({})]",
                            n(&b.list),
                            ix_expr(r, "0", &wide)
                        ),
                    };
                    tests.push(format!("{} != {}", object(a), object(b)));
                }
                // An empty loop runs either copy; the slow one needs no proof.
                vec![
                    format!(
                        "{{ sct_i128 sct_lo = {}, sct_hi = (sct_i128){} - 1; (void)sct_lo;",
                        n(cur),
                        n(stop)
                    ),
                    format!(
                        "  {} = sct_lo <= sct_hi && {}; }}",
                        n(dst),
                        tests.join(" && ")
                    ),
                ]
            }
            Inst::NewEnum {
                dst,
                variant,
                payload,
            } => {
                let t = ty(dst);
                let mut v = vec![format!("{}.tag = {variant};", n(dst))];
                let ptypes = self
                    .types
                    .variants(&t)
                    .and_then(|vs| vs.get(*variant).map(|(_, p)| p.clone()))
                    .unwrap_or_default();
                for (i, p) in payload.iter().enumerate() {
                    let slot = format!("{}.u.v{variant}.f{i}", n(dst));
                    if self.types.is_boxed(&t, *variant, i) {
                        let bt = box_tag(&ptypes[i]);
                        let bm = format!("box_{}", Types::mangle(&ptypes[i]));
                        v.push(format!(
                            "{slot} = ({bt} *)sct_new(sizeof({bt}), &sct_t_{bm}, __func__);"
                        ));
                        v.push(format!("{slot}->v = {};", n(p)));
                    } else {
                        v.push(format!("{slot} = {};", n(p)));
                    }
                }
                v
            }
            Inst::Dup { src } => self.dup_code(f.ty(*src), &n(src)).into_iter().collect(),
            Inst::Drop { src } => match self.drop_code(f.ty(*src), &n(src)) {
                Some(d) => vec![format!("{d} {} = {};", n(src), self.zero_expr(f.ty(*src)))],
                None => vec![],
            },
            Inst::Forget { src } => vec![format!("{} = {};", n(src), self.zero_expr(f.ty(*src)))],
            Inst::NewMap { dst } => {
                let tag = Types::struct_tag(f.ty(*dst));
                vec![format!("{} = {tag}_new(__func__);", n(dst))]
            }
            Inst::MapGet { dst, map, key, loc } => {
                let mt = f.ty(*map).clone();
                let (k, v) = Self::map_kv(&mt).unwrap_or((Type::Error, Type::Error));
                let tag = Types::struct_tag(&mt);
                let fmt_key = self.fmt_stmt(&k, "&sct_kb", &n(key), "0", "0");
                let l = self.loc(*loc);
                vec![
                    format!(
                        "{{ {} *sct_p = {tag}_find({}, {});",
                        self.ct(&v),
                        n(map),
                        n(key)
                    ),
                    "  if (SCT_UNLIKELY(sct_p == NULL)) { sct_buf sct_kb = {NULL, 0, 0};"
                        .to_string(),
                    format!("    sct_buf_puts(&sct_kb, \"the key is \"); {fmt_key}"),
                    format!("    sct_key_error(&sct_kb, {l}); }}"),
                    format!("  {} = *sct_p; }}", n(dst)),
                ]
            }
            Inst::MapSet { map, key, value } => {
                let tag = Types::struct_tag(f.ty(*map));
                vec![format!("{tag}_set({}, {}, {});", n(map), n(key), n(value))]
            }
            Inst::MapMethod {
                dst,
                method,
                map,
                args,
            } => {
                let mt = f.ty(*map).clone();
                let (k, v) = Self::map_kv(&mt).unwrap_or((Type::Error, Type::Error));
                let (tag, m) = (Types::struct_tag(&mt), Types::mangle(&mt));
                let (d, mp) = (n(dst), n(map));
                let a = |i: usize| n(&args[i]);
                match method.as_str() {
                    "get" => vec![
                        format!("{{ {} *sct_p = {tag}_find({mp}, {});", self.ct(&v), a(0)),
                        format!(
                            "  if (sct_p != NULL) {{ {d}.tag = 0; {d}.u.v0.f0 = *sct_p; SCT_DUPV_{m}({d}.u.v0.f0); }}"
                        ),
                        format!("  else {{ {d}.tag = 1; }} }}"),
                    ],
                    "get_or" => vec![format!(
                        "{{ {} *sct_p = {tag}_find({mp}, {}); {d} = sct_p != NULL ? *sct_p : {}; SCT_DUPV_{m}({d}); }}",
                        self.ct(&v),
                        a(0),
                        a(1)
                    )],
                    "contains" => vec![format!("{d} = {tag}_find({mp}, {}) != NULL;", a(0))],
                    "remove" => vec![format!("{d} = {tag}_remove({mp}, {});", a(0))],
                    "add" => vec![format!("{tag}_set({mp}, {}, true);", a(0))],
                    "clear" => vec![format!("{tag}_clear({mp});")],
                    "copy" => vec![format!("{d} = {tag}_copy({mp}, __func__);")],
                    "keys" | "items" | "values" => {
                        let (ty, field, dup) = if method == "values" {
                            (v, "val", format!("SCT_DUPV_{m}"))
                        } else {
                            (k, "key", format!("SCT_DUPK_{m}"))
                        };
                        let lt = Types::struct_tag(&Type::list(ty.clone()));
                        vec![
                            format!("{d} = {lt}_new(0, __func__);"),
                            format!(
                                "for (int64_t sct_j = 0; sct_j < {mp}->n; sct_j++) {{ if (!{mp}->e[sct_j].live) continue; {} sct_x = {mp}->e[sct_j].{field}; {dup}(sct_x); {lt}_append({d}, sct_x); }}",
                                self.ct(&ty)
                            ),
                        ]
                    }
                    _ => vec![],
                }
            }
            Inst::ListMethod {
                dst,
                method,
                list,
                args,
                loc,
            } => {
                let tag = Types::struct_tag(f.ty(*list));
                let mut vals = vec![n(list)];
                vals.extend(args.iter().map(n));
                if method == "pop" {
                    vals.push(self.loc(*loc));
                }
                let call = format!("{tag}_{method}({})", vals.join(", "));
                if *f.ty(*dst) == Type::Prim(Prim::None) {
                    vec![format!("{call};")]
                } else {
                    vec![format!("{} = {call};", n(dst))]
                }
            }
            Inst::Intrinsic { dst, name, args } => {
                let vals: Vec<String> = args.iter().map(n).collect();
                let call = format!(
                    "sct_i_{}({})",
                    name.trim_start_matches("__"),
                    vals.join(", ")
                );
                if *f.ty(*dst) == Type::Prim(Prim::None) {
                    vec![format!("{call};")]
                } else {
                    vec![format!("{} = {call};", n(dst))]
                }
            }
            Inst::StrAppend { dst, rhs } => {
                vec![format!(
                    "{d} = sct_str_append({d}, {});",
                    n(rhs),
                    d = n(dst)
                )]
            }
            Inst::Move { dst, src } => vec![format!(
                "{} = {}; {} = {};",
                n(dst),
                n(src),
                n(src),
                self.zero_expr(f.ty(*src))
            )],
            Inst::EnumTag { dst, src } => vec![format!("{} = (int64_t){}.tag;", n(dst), n(src))],
            Inst::EnumPayload {
                dst,
                src,
                variant,
                index,
            } => {
                let t = ty(src);
                let boxed = if self.types.is_boxed(&t, *variant, *index) {
                    "->v"
                } else {
                    ""
                };
                vec![format!(
                    "{} = {}.u.v{variant}.f{index}{boxed};",
                    n(dst),
                    n(src)
                )]
            }
            Inst::LoadGlobal { dst, id } => {
                vec![format!("{} = {};", n(dst), self.global_name(*id))]
            }
            Inst::StoreGlobal { id, src } => {
                let g = &self.p.globals[*id as usize];
                let name = self.global_name(*id);
                match self.drop_code(&g.ty, "sct_old") {
                    // It may have a value already.
                    Some(d) if g.variable => {
                        let ct = self.ct(&g.ty);
                        vec![format!(
                            "{{ {ct} sct_old = {name}; {name} = {}; {d} }}",
                            n(src)
                        )]
                    }
                    _ => vec![format!("{name} = {};", n(src))],
                }
            }
            Inst::FuncValue { dst, .. } => vec![format!("{} = (sct_fn)0;", n(dst))],
            Inst::RangeContinues {
                dst,
                cur,
                stop,
                step,
            } => {
                let (c, s, st) = (n(cur), n(stop), n(step));
                let e = match consts.get(step) {
                    Some(Const::Int(k)) if *k > 0 => format!("{c} < {s}"),
                    Some(Const::Int(k)) if *k < 0 => format!("{c} > {s}"),
                    _ => format!("({st} > 0) ? ({c} < {s}) : ({c} > {s})"),
                };
                vec![format!("{} = {e};", n(dst))]
            }
            Inst::RangeAdvance {
                dst,
                cur,
                stop,
                step,
            } => {
                let t = self.ct(f.ty(*cur));
                let (d, c, s, st) = (n(dst), n(cur), n(stop), n(step));
                if matches!(consts.get(step), Some(Const::Int(1))) {
                    // `cur < stop` held, so `cur + 1` cannot overflow.
                    vec![format!("{d} = ({t})({c} + 1);")]
                } else {
                    vec![
                        format!("{{ {t} sct_next;"),
                        format!("  if (__builtin_add_overflow({c}, {st}, &sct_next)) {d} = {s};"),
                        format!("  else {d} = sct_next; }}"),
                    ]
                }
            }
        }
    }

    fn field_name(&self, obj_ty: &Type, field: usize) -> String {
        if let Type::Struct(sname) = obj_ty
            && let Some(def) = self.p.structs.iter().find(|s| &s.name == sname)
        {
            return def.fields[field].0.clone();
        }
        String::new()
    }

    // ---- operators ----

    fn binary_expr(
        &mut self,
        f: &Func,
        op: BinOp,
        lhs: LocalId,
        rhs: LocalId,
        loc: Span,
    ) -> String {
        let (a, b) = (Self::local_name(f, lhs), Self::local_name(f, rhs));
        let t = f.ty(lhs).clone();
        let cmp = |sym: &str| format!("{a} {sym} {b}");
        if matches!(t, Type::Vec(..)) {
            let name = match op {
                BinOp::Add => "add",
                BinOp::Sub => "sub",
                BinOp::Mul => "mul",
                BinOp::Div => "div",
                BinOp::BitAnd => "and",
                BinOp::BitOr => "or",
                BinOp::BitXor => "xor",
                BinOp::Lt => "lt",
                BinOp::Le => "le",
                BinOp::Gt => "gt",
                BinOp::Ge => "ge",
                BinOp::Eq => "eq",
                BinOp::Ne => "ne",
                _ => return "0 /* operator on a vector */".to_string(),
            };
            return format!("{}_{name}({a}, {b})", self.ct(&t));
        }
        if t == Type::Prim(Prim::Str) {
            return match op {
                BinOp::Add => format!("sct_str_concat({a}, {b})"),
                BinOp::Eq => format!("sct_str_eq({a}, {b})"),
                BinOp::Ne => format!("!sct_str_eq({a}, {b})"),
                BinOp::Lt => format!("sct_str_cmp({a}, {b}) < 0"),
                BinOp::Le => format!("sct_str_cmp({a}, {b}) <= 0"),
                BinOp::Gt => format!("sct_str_cmp({a}, {b}) > 0"),
                BinOp::Ge => format!("sct_str_cmp({a}, {b}) >= 0"),
                _ => "sct_internal(\"bad string operator\")".to_string(),
            };
        }
        if lhs == rhs && !t.is_float() && !matches!(t, Type::Prim(Prim::Str)) {
            // `x == x` on ints and bools: the C compiler warns about a comparison with itself.
            match op {
                BinOp::Eq | BinOp::Le | BinOp::Ge => return "1".to_string(),
                BinOp::Ne | BinOp::Lt | BinOp::Gt => return "0".to_string(),
                _ => {}
            }
        }
        match op {
            BinOp::Eq => return cmp("=="),
            BinOp::Ne => return cmp("!="),
            BinOp::Lt => return cmp("<"),
            BinOp::Le => return cmp("<="),
            BinOp::Gt => return cmp(">"),
            BinOp::Ge => return cmp(">="),
            _ => {}
        }
        let Some(p) = t.prim() else {
            return "0 /* operator on a non-number */".to_string();
        };
        let ct = self.ct(&t);
        let l = self.loc(loc);
        let suf = p.name();
        if p.is_int() {
            match op {
                BinOp::Add => format!("SCT_ADD({suf}, {ct}, {a}, {b}, {l}, \"{suf}\")"),
                BinOp::Sub => format!("SCT_SUB({suf}, {ct}, {a}, {b}, {l}, \"{suf}\")"),
                BinOp::Mul => format!("SCT_MUL({suf}, {ct}, {a}, {b}, {l}, \"{suf}\")"),
                BinOp::FloorDiv => format!("sct_fdiv_{suf}({a}, {b}, {l})"),
                BinOp::Mod => format!("sct_mod_{suf}({a}, {b}, {l})"),
                BinOp::Pow => format!("sct_pow_{suf}({a}, {b}, {l})"),
                BinOp::Shl => format!("sct_shl_{suf}({a}, {b}, {l})"),
                BinOp::Shr => format!("sct_shr_{suf}({a}, {b}, {l})"),
                BinOp::BitAnd => format!("({ct})({a} & {b})"),
                BinOp::BitOr => format!("({ct})({a} | {b})"),
                BinOp::BitXor => format!("({ct})({a} ^ {b})"),
                _ => "sct_internal(\"bad integer operator\")".to_string(),
            }
        } else {
            match op {
                BinOp::Add => format!("({ct})({a} + {b})"),
                BinOp::Sub => format!("({ct})({a} - {b})"),
                BinOp::Mul => format!("({ct})({a} * {b})"),
                BinOp::Div => format!("sct_div_{suf}({a}, {b}, {l})"),
                BinOp::FloorDiv => format!("sct_fdiv_{suf}({a}, {b}, {l})"),
                BinOp::Mod => format!("sct_mod_{suf}({a}, {b}, {l})"),
                BinOp::Pow => format!("sct_pow_{suf}({a}, {b}, {l})"),
                _ => "sct_internal(\"bad float operator\")".to_string(),
            }
        }
    }

    fn convert_expr(
        &mut self,
        f: &Func,
        dst: LocalId,
        src: LocalId,
        name: &str,
        loc: Span,
    ) -> String {
        let s = Self::local_name(f, src);
        let from = f.ty(src).prim().unwrap_or(Prim::I64);
        let to = f.ty(dst).prim().unwrap_or(Prim::I64);
        let l = self.loc(loc);
        let ct = self.ct(f.ty(dst));
        let q = c_string(name.as_bytes());
        if to.is_int() {
            let (lo, hi) = to.int_range().unwrap_or((0, 0));
            if from.is_int() {
                format!(
                    "({ct})sct_convert_int((sct_i128){s}, {}, {}, {q}, {l})",
                    i128_expr(lo),
                    i128_expr(hi)
                )
            } else {
                // The bounds as doubles: the minimum, and one more than the maximum (both exact).
                let hi_excl = (hi + 1) as f64;
                format!(
                    "({ct})sct_float_to_int((double){s}, {}, {}, {q}, {l})",
                    c_double(lo as f64),
                    c_double(hi_excl)
                )
            }
        } else if to == Prim::F32 && from.is_int() {
            // Through a double, like the prototype (which rounds twice).
            format!("(float)(double){s}")
        } else {
            format!("({ct}){s}")
        }
    }

    // ---- built-ins and formatting ----

    fn builtin(
        &mut self,
        f: &Func,
        dst: Option<LocalId>,
        which: Builtin,
        args: &[LocalId],
        loc: Span,
    ) -> Vec<String> {
        let n = |l: &LocalId| Self::local_name(f, *l);
        // `__str__` of an object can fail: then this is the place.
        let mut place = Vec::new();
        if matches!(which, Builtin::Print | Builtin::Str)
            && args
                .iter()
                .any(|a| crate::python::holds_object(self.p, f.ty(*a)))
        {
            place.push(format!("sct_py_at({});", self.loc(loc)));
        }
        match which {
            Builtin::Print => {
                let mut v = place;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        v.push("sct_buf_putc(&sct_print_buf, ' ');".to_string());
                    }
                    v.push(self.fmt_stmt(f.ty(*a), "&sct_print_buf", &n(a), "1", "1"));
                }
                v.push("sct_print_end();".to_string());
                if let Some(d) = dst {
                    v.push(format!("{} = 0;", n(&d)));
                }
                v
            }
            Builtin::Str => {
                let a = args[0];
                let mut v = place;
                v.push("{".to_string());
                v.push("    sct_buf sct_b = {NULL, 0, 0};".to_string());
                v.push(format!(
                    "    {}",
                    self.fmt_stmt(f.ty(a), "&sct_b", &n(&a), "1", "1")
                ));
                if let Some(d) = dst {
                    v.push(format!("    {} = sct_buf_take(&sct_b);", n(&d)));
                }
                v.push("    free(sct_b.data);".to_string());
                v.push("}".to_string());
                v
            }
            Builtin::Len => {
                let (d, a) = (dst, args[0]);
                let e = if f.ty(a) == &Type::Prim(Prim::Str) {
                    format!("sct_str_len({})", n(&a))
                } else {
                    format!("{}->len", n(&a))
                };
                d.map(|d| vec![format!("{} = {e};", n(&d))])
                    .unwrap_or_default()
            }
            Builtin::Abs => {
                let a = args[0];
                let Some(d) = dst else { return vec![] };
                let t = f.ty(a).clone();
                let e = match t.prim() {
                    Some(Prim::F64) => format!("fabs({})", n(&a)),
                    Some(Prim::F32) => format!("fabsf({})", n(&a)),
                    Some(p) => {
                        let l = self.loc(loc);
                        format!("sct_abs_{}({}, {l})", p.name(), n(&a))
                    }
                    None => n(&a),
                };
                vec![format!("{} = {e};", n(&d))]
            }
            Builtin::Min | Builtin::Max => {
                let (a, b) = (args[0], args[1]);
                let Some(d) = dst else { return vec![] };
                // Python's min(a, b) is `b if b < a else a`; max(a, b) is `b if b > a else a`.
                let cmp = if which == Builtin::Min { "<" } else { ">" };
                vec![format!(
                    "{} = ({} {cmp} {}) ? {} : {};",
                    n(&d),
                    n(&b),
                    n(&a),
                    n(&b),
                    n(&a)
                )]
            }
            Builtin::Sqrt => {
                let a = args[0];
                let Some(d) = dst else { return vec![] };
                let l = self.loc(loc);
                let ct = self.ct(f.ty(a));
                vec![
                    format!(
                        "if ({} < 0) sct_panic(\"E0505\", \"square root of a negative number\", {l}, \"\");",
                        n(&a)
                    ),
                    format!("{} = ({ct})sqrt((double){});", n(&d), n(&a)),
                ]
            }
        }
    }

    /// A statement that appends the text of `val` (of type `ty`) to the buffer `buf`.
    /// `top` and `known` are C expressions: strings are quoted unless `top`; `f32` values print with
    /// 32-bit digits only when `known` (the prototype's rule, see docs/decisions.md).
    fn fmt_stmt(&mut self, ty: &Type, buf: &str, val: &str, top: &str, known: &str) -> String {
        match ty {
            Type::Prim(p) => match p {
                Prim::I8 | Prim::I16 | Prim::I32 | Prim::I64 => {
                    format!("sct_buf_i64({buf}, (int64_t){val});")
                }
                Prim::U8 | Prim::U16 | Prim::U32 | Prim::U64 => {
                    format!("sct_buf_u64({buf}, (uint64_t){val});")
                }
                Prim::F64 => format!("sct_buf_f64({buf}, {val});"),
                Prim::F32 => match known {
                    "1" => format!("sct_buf_f32({buf}, {val});"),
                    "0" => format!("sct_buf_f64({buf}, (double){val});"),
                    _ => format!(
                        "if ({known}) sct_buf_f32({buf}, {val}); else sct_buf_f64({buf}, (double){val});"
                    ),
                },
                Prim::Bool => format!("sct_buf_bool({buf}, {val});"),
                Prim::Str => format!("sct_buf_str({buf}, {val}, {top});"),
                Prim::Py => format!("sct_py_format({buf}, {val}, {top});"),
                Prim::None | Prim::Packed => {
                    format!("sct_buf_puts({buf}, \"None\"); (void){val};")
                }
            },
            Type::Tensor { .. } => format!("sct_t_format({buf}, {val});"),
            Type::Func { .. } | Type::Grad { .. } | Type::Error => {
                format!("sct_buf_puts({buf}, \"<function>\"); (void){val};")
            }
            _ => {
                let m = Types::mangle(ty);
                self.need_fmt(ty);
                format!("sct_fmt_{m}({buf}, {val}, {top}, {known});")
            }
        }
    }

    fn need_fmt(&mut self, ty: &Type) {
        let m = Types::mangle(ty);
        if !self.fmts.contains_key(&m) {
            self.fmts.insert(m.clone(), ty.clone());
            self.fmt_order.push(m);
        }
    }

    /// The formatter functions for every composite type that `print`/`str` can reach: (the
    /// prototypes, the definitions).
    fn emit_formatters(&mut self) -> (String, String) {
        let mut protos = String::from("/* ---- formatting values for print and str ---- */\n");
        let mut defs = String::new();
        let mut done = 0;
        while done < self.fmt_order.len() {
            let m = self.fmt_order[done].clone();
            done += 1;
            let ty = self.fmts[&m].clone();
            let ct = self.ct(&ty);
            let head = format!(
                "static SCT_UNUSED void sct_fmt_{m}(sct_buf *b, {ct} v, int top, int known)"
            );
            let _ = writeln!(protos, "{head};");
            let mut body = self.formatter_body(&ty);
            // `__str__` of an object in it can change everything around it, so this must not go away meanwhile.
            if crate::python::holds_object(self.p, &ty)
                && let (Some(dup), Some(drop)) = (self.dup_code(&ty, "v"), self.drop_code(&ty, "v"))
            {
                let end = format!("{{ {drop} return; }}");
                body = body.replace("return;", &end);
                body = format!("    {dup}\n{body}    {drop}\n");
            }
            // A struct can be in itself.
            if matches!(ty, Type::Struct(_)) {
                let limit = "    if (sct_fmt_depth >= 200) {\n        sct_buf_puts(b, \"...\");\n        return;\n    }\n    sct_fmt_depth++;\n";
                body = format!("{limit}{body}    sct_fmt_depth--;\n");
            }
            let _ = writeln!(
                defs,
                "{head} {{\n    (void)top;\n    (void)known;\n{body}}}\n"
            );
        }
        protos.push('\n');
        (protos, defs)
    }

    fn formatter_body(&mut self, ty: &Type) -> String {
        let mut s = String::new();
        match ty {
            Type::Dict(k, val) => {
                s.push_str("    sct_buf_putc(b, '{');\n    int first = 1;\n");
                s.push_str("    for (int64_t j = 0; j < v->n; j++) {\n        if (!v->e[j].live) continue;\n");
                s.push_str("        if (!first) sct_buf_puts(b, \", \");\n        first = 0;\n");
                let key = self.fmt_stmt(k, "b", "v->e[j].key", "0", "known");
                let item = self.fmt_stmt(val, "b", "v->e[j].val", "0", "known");
                let _ = writeln!(
                    s,
                    "        {key}\n        sct_buf_puts(b, \": \");\n        {item}"
                );
                s.push_str("    }\n    sct_buf_putc(b, '}');\n");
            }
            Type::Set(elem) => {
                s.push_str("    if (v->len == 0) {\n        sct_buf_puts(b, \"set()\");\n        return;\n    }\n");
                s.push_str("    sct_buf_putc(b, '{');\n    int first = 1;\n");
                s.push_str("    for (int64_t j = 0; j < v->n; j++) {\n        if (!v->e[j].live) continue;\n");
                s.push_str("        if (!first) sct_buf_puts(b, \", \");\n        first = 0;\n");
                let item = self.fmt_stmt(elem, "b", "v->e[j].key", "0", "known");
                let _ = writeln!(s, "        {item}");
                s.push_str("    }\n    sct_buf_putc(b, '}');\n");
            }
            Type::List(elem) => {
                s.push_str("    sct_buf_putc(b, '[');\n");
                s.push_str("    for (int64_t i = 0; i < v->len; i++) {\n");
                s.push_str("        if (i > 0) sct_buf_puts(b, \", \");\n");
                let item = self.fmt_stmt(elem, "b", "v->data[i]", "0", "known");
                let _ = writeln!(s, "        {item}");
                s.push_str("    }\n    sct_buf_putc(b, ']');\n");
            }
            Type::Vec(p, n) => {
                let item = self.fmt_stmt(&Type::Prim(*p), "b", "v.v[i]", "0", "known");
                let _ = writeln!(
                    s,
                    "    sct_buf_puts(b, \"vec[\");\n    for (int i = 0; i < {n}; i++) {{\n        if (i > 0) sct_buf_puts(b, \", \");\n        {item}\n    }}\n    sct_buf_putc(b, ']');"
                );
            }
            Type::Struct(name) => {
                let fields = self
                    .p
                    .structs
                    .iter()
                    .find(|d| &d.name == name)
                    .map(|d| d.fields.clone())
                    .unwrap_or_default();
                let _ = writeln!(
                    s,
                    "    sct_buf_puts(b, {});",
                    c_string(format!("{name}(").as_bytes())
                );
                for (i, (fname, fty)) in fields.iter().enumerate() {
                    let sep = if i > 0 { ", " } else { "" };
                    let _ = writeln!(
                        s,
                        "    sct_buf_puts(b, {});",
                        c_string(format!("{sep}{fname}=").as_bytes())
                    );
                    let item = self.fmt_stmt(fty, "b", &format!("v->f_{fname}"), "0", "0");
                    let _ = writeln!(s, "    {item}");
                }
                s.push_str("    sct_buf_putc(b, ')');\n");
            }
            _ => {
                // Enum, Option, Result: a switch on the tag. Option and Result print without the
                // type name (`Some(3)`); a user enum prints as `Shape.Circle(1.0)`.
                let variants = self.types.variants(ty).unwrap_or_default();
                let prefix = match ty {
                    Type::Enum(n) => format!("{n}."),
                    _ => String::new(),
                };
                s.push_str("    switch (v.tag) {\n");
                for (vi, (vname, payload)) in variants.iter().enumerate() {
                    let _ = writeln!(s, "    case {vi}:");
                    let _ = writeln!(
                        s,
                        "        sct_buf_puts(b, {});",
                        c_string(format!("{prefix}{vname}").as_bytes())
                    );
                    if !payload.is_empty() {
                        s.push_str("        sct_buf_putc(b, '(');\n");
                        for (pi, pty) in payload.iter().enumerate() {
                            if pi > 0 {
                                s.push_str("        sct_buf_puts(b, \", \");\n");
                            }
                            let boxed = if self.types.is_boxed(ty, vi, pi) {
                                "->v"
                            } else {
                                ""
                            };
                            let item = self.fmt_stmt(
                                pty,
                                "b",
                                &format!("v.u.v{vi}.f{pi}{boxed}"),
                                "0",
                                "0",
                            );
                            let _ = writeln!(s, "        {item}");
                        }
                        s.push_str("        sct_buf_putc(b, ')');\n");
                    }
                    s.push_str("        break;\n");
                }
                s.push_str("    default: break;\n    }\n");
            }
        }
        s
    }
}

/// The C struct tag of the box that holds one value of `ty` (for recursive enums).
/// An affine index as a C expression in 128 bits, with `var` for the loop variable.
fn ix_expr(e: &Ix, var: &str, local: &dyn Fn(&LocalId) -> String) -> String {
    let two = |a: &Ix, op: &str, b: &Ix| {
        format!(
            "({} {op} {})",
            ix_expr(a, var, local),
            ix_expr(b, var, local)
        )
    };
    match e {
        Ix::Var => var.to_string(),
        Ix::Local(l) => local(l),
        Ix::Const(v) => format!(
            "(sct_i128){}",
            c_int(i128::from(*v), &Type::Prim(Prim::I64))
        ),
        Ix::Add(a, b) => two(a, "+", b),
        Ix::Sub(a, b) => two(a, "-", b),
        Ix::Mul(a, b) => two(a, "*", b),
    }
}

fn box_tag(ty: &Type) -> String {
    format!("sct_box_{}", Types::mangle(ty))
}

fn i128_expr(v: i128) -> String {
    if v == i128::from(i64::MIN) {
        "(sct_i128)INT64_MIN".to_string()
    } else if v > i128::from(i64::MAX) {
        format!("(sct_i128)UINT64_C({v})")
    } else {
        format!("(sct_i128)INT64_C({v})")
    }
}

/// Locals that are assigned exactly once, by a `Const` instruction or by a copy of such a local
/// (so their value is known: the loop step of `range(0, n)` is the constant 1).
fn single_def_consts(f: &Func) -> HashMap<LocalId, Const> {
    let mut defs: HashMap<LocalId, usize> = HashMap::new();
    for b in &f.blocks {
        for i in &b.insts {
            if let Some(d) = scepter_ir::validate::def(i) {
                *defs.entry(d).or_insert(0) += 1;
            }
        }
    }
    let mut consts: HashMap<LocalId, Const> = HashMap::new();
    // Copies of constants are found in a few rounds (a copy of a copy).
    for _ in 0..3 {
        for b in &f.blocks {
            for i in &b.insts {
                match i {
                    Inst::Const { dst, value } if defs.get(dst) == Some(&1) => {
                        consts.insert(*dst, value.clone());
                    }
                    Inst::Copy { dst, src } if defs.get(dst) == Some(&1) => {
                        if let Some(c) = consts.get(src).cloned() {
                            consts.insert(*dst, c);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    consts
}

// ---- the helper file of the LLVM back end (P3-M6) ----

/// The C half of an LLVM build. The IR does control flow, scalar arithmetic, calls, fields, list
/// items and reference counts itself; everything else (printing, strings, enums, list and dict
/// methods, conversions, intrinsics ...) runs here, in C functions made from the C back end's own
/// code for that instruction, so both back ends share one definition of what each instruction
/// does. A helper takes a pointer to each local it reads or writes; no value crosses the boundary
/// by value, so the IR never has to follow the C calling convention for structs.
pub struct Helpers<'a> {
    g: Gen<'a>,
    bodies: String,
    by_text: HashMap<String, String>,
    asserts: Vec<String>,
    enum_wrappers: Vec<Type>,
}

impl<'a> Helpers<'a> {
    pub fn new(program: &'a Program, source: &'a SourceMap, opts: &'a Options) -> Self {
        let mut g = Gen::new(program, source, opts);
        g.tracked = g.cycle_capable();
        g.ext = true;
        Helpers {
            g,
            bodies: String::new(),
            by_text: HashMap::new(),
            asserts: Vec::new(),
            enum_wrappers: Vec::new(),
        }
    }

    /// The locals a helper for `inst` receives, in parameter order (reads, then the result).
    pub fn helper_locals(inst: &Inst) -> Vec<LocalId> {
        let mut v: Vec<LocalId> = Vec::new();
        for l in scepter_ir::validate::uses(inst)
            .into_iter()
            .chain(scepter_ir::validate::def(inst))
        {
            if !v.contains(&l) {
                v.push(l);
            }
        }
        v
    }

    /// The name of a C function `void name(T0 *, T1 *, ...)` that runs `inst` (of function `f`) on
    /// the locals of `helper_locals(inst)`. Identical helpers are shared.
    pub fn inst(&mut self, f: &Func, inst: &Inst) -> String {
        let locals = Self::helper_locals(inst);
        let lines = self.g.emit_inst(f, inst, &HashMap::new());
        let site = c_string(Gen::func_name(f).as_bytes());
        let mut params = Vec::new();
        let mut body = String::new();
        for (i, l) in locals.iter().enumerate() {
            let ct = self.g.ct(f.ty(*l));
            let name = Gen::local_name(f, *l);
            params.push(format!("{ct} *p{i}"));
            let _ = writeln!(body, "    {ct} {name} = *p{i};\n    (void){name};");
        }
        for line in &lines {
            let _ = writeln!(body, "    {}", line.replace("__func__", &site));
        }
        if let Some(d) = scepter_ir::validate::def(inst) {
            let i = locals.iter().position(|l| *l == d).unwrap_or(0);
            let _ = writeln!(body, "    *p{i} = {};", Gen::local_name(f, d));
        }
        let params = if params.is_empty() {
            "void".to_string()
        } else {
            params.join(", ")
        };
        let key = format!("({params}) {{\n{body}}}");
        if let Some(name) = self.by_text.get(&key) {
            return name.clone();
        }
        let name = format!("sct_h{}", self.by_text.len());
        let _ = writeln!(self.bodies, "void {name}{key}\n");
        self.by_text.insert(key, name.clone());
        name
    }

    /// The location record for `span`: the IR refers to it as `@L<n>`.
    pub fn loc(&mut self, span: Span) -> String {
        self.g.loc(span).trim_start_matches('&').to_string()
    }

    /// Wrappers `sct_hdup_<m>(T *)` and `sct_hdrop_<m>(T *)` for an enum-like heap type.
    pub fn enum_rc(&mut self, ty: &Type) -> (String, String) {
        if !self.enum_wrappers.contains(ty) {
            self.enum_wrappers.push(ty.clone());
        }
        let m = Types::mangle(ty);
        (format!("sct_hdup_{m}"), format!("sct_hdrop_{m}"))
    }

    /// Is a drop of a value of `ty` a possible root of a garbage cycle (`sct_drop_cyc`)?
    pub fn tracked(&self, ty: &Type) -> bool {
        self.g.tracked.contains(&Types::mangle(ty))
    }

    /// The payload types of each variant of an enum-like type, and which are boxed (pointers).
    pub fn variants(&self, ty: &Type) -> Vec<Vec<(Type, bool)>> {
        self.g
            .types
            .variants(ty)
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(vi, (_, payload))| {
                payload
                    .iter()
                    .enumerate()
                    .map(|(pi, p)| (p.clone(), self.g.types.is_boxed(ty, vi, pi)))
                    .collect()
            })
            .collect()
    }

    pub fn c_type(&self, ty: &Type) -> String {
        self.g.ct(ty)
    }

    pub fn struct_tag(ty: &Type) -> String {
        Types::struct_tag(ty)
    }

    pub fn mangle(ty: &Type) -> String {
        Types::mangle(ty)
    }

    pub fn func_name(f: &Func) -> String {
        Gen::func_name(f)
    }

    /// The C name of field `index` of struct type `ty`.
    pub fn field_name(&self, ty: &Type, index: usize) -> String {
        format!("f_{}", self.g.field_name(ty, index))
    }

    /// Make the C compiler check a size and alignment the IR relies on.
    pub fn assert_layout(&mut self, c_type: &str, size: u64, align: u64) {
        let a = format!(
            "_Static_assert(sizeof({c_type}) == {size} && _Alignof({c_type}) == {align}, \"layout of {c_type}\");"
        );
        if !self.asserts.contains(&a) {
            self.asserts.push(a);
        }
    }

    /// Make the C compiler check the offset of a member the IR reads or writes.
    pub fn assert_offset(&mut self, tag: &str, member: &str, offset: u64) {
        let a = format!(
            "_Static_assert(offsetof({tag}, {member}) == {offset}, \"offset of {tag}.{member}\");"
        );
        if !self.asserts.contains(&a) {
            self.asserts.push(a);
        }
    }

    /// The whole helper file.
    pub fn finish(mut self) -> String {
        let formatters = self.g.emit_formatters();
        let mut out = String::new();
        let _ = writeln!(
            out,
            "/* Generated by scepter {} from {}: the C half of an LLVM build. Do not edit. */",
            self.g.opts.version,
            self.g.src.main().name
        );
        out.push_str(self.g.include());
        self.g.emit_types(&mut out);
        self.g.emit_locs(&mut out);
        self.g.emit_globals(&mut out);
        out.push_str(&formatters.0);
        out.push_str("/* ---- helpers called by the IR ---- */\n");
        out.push_str(&self.bodies);
        out.push_str(&formatters.1);
        for t in &self.enum_wrappers {
            let (m, ct) = (Types::mangle(t), self.g.ct(t));
            let _ = writeln!(
                out,
                "void sct_hdup_{m}({ct} *v) {{ sct_dup_{m}(*v); }}\nvoid sct_hdrop_{m}({ct} *v) {{ sct_drop_{m}(*v); }}"
            );
        }
        // Errors the IR raises itself.
        out.push_str(
            "void sct_h_index_error(const sct_loc *l, int64_t i, int64_t len, int uns) {\n    sct_index_error(l, uns ? (sct_i128)(uint64_t)i : (sct_i128)i, len);\n}\n",
        );
        // The constants hold references too: given back before the leak check.
        out.push_str("void sct_h_drop_globals(void) {\n");
        for (i, g) in self.g.p.globals.iter().enumerate() {
            if g.literal.is_none()
                && let Some(d) = self.g.drop_code(&g.ty, &self.g.global_name(i as u32))
            {
                let _ = writeln!(out, "    {d}");
            }
        }
        out.push_str("}\n\n");
        if let Some(all) = &self.g.p.exports {
            out.push_str(&self.g.module(all));
        }
        out.push_str("/* ---- the layout the IR relies on ---- */\n");
        for a in &self.asserts {
            let _ = writeln!(out, "{a}");
        }
        out
    }
}
