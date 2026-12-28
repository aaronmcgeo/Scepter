//! The `par for` race checker (DQ-38, P3-M7): E0415 "possible data race" and E0416.
//!
//! A line-by-line port of the prototype's `race.py` (same walk order, same messages); its module
//! documentation explains the rule. In short: a `par for` body may assign only to its own variables
//! and to `out[i]` (`i` the loop variable); writes through data computed from outer variables
//! ("tainted"), calls of functions that change such data (per-function summaries), input/output,
//! and `return`/`break` of the loop are rejected. Conservative: it may reject a safe program, never
//! accept a racy one.

use std::collections::{BTreeSet, HashMap, HashSet};

use scepter_syntax::ast::{Expr, ExprKind, PatternKind, Stmt, StmtKind};
use scepter_syntax::diagnostics::Diagnostic;
use scepter_syntax::source::Span;

use crate::types::{PY, Type};

const LIST_WRITES: [&str; 8] = [
    "append", "pop", "insert", "remove", "sort", "reverse", "clear", "extend",
];
const MAP_WRITES: [&str; 3] = ["add", "remove", "clear"];
const IO_INTRINSICS: [&str; 11] = [
    "__read_line",
    "__stdin_eof",
    "__eprint",
    "__write",
    "__set_threads",
    "__tune",
    "__file_read",
    "__file_write",
    "__file_exists",
    "__file_remove",
    "__io_error",
];

const RACE: &str = "possible data race";
const RACE_HELP: &str = "in a `par for` body, assign only to variables declared in the body and to \
                         `out[i]`, where `i` is the loop variable";
const NOT_ALLOWED: &str = "not allowed in a `par for` body";
const NOT_ALLOWED_HELP: &str =
    "store each iteration's result in `out[i]` and use it after the loop";
const WRITE: &str = "this changes data that other iterations can reach";

#[derive(Clone, Default, PartialEq)]
struct Summary {
    io: bool,
    muts: BTreeSet<usize>,
}

/// A function or method: its parameter names (`self` first) and body.
pub struct Func<'m> {
    pub params: Vec<String>,
    pub body: &'m [Stmt],
}

/// A `par for` and the local variables visible where it starts.
pub struct ParLoop<'m> {
    pub stmt: &'m Stmt,
    pub outer: HashSet<String>,
}

fn names_in<'e>(e: &'e Expr, out: &mut Vec<&'e str>) {
    match &e.kind {
        ExprKind::Name(n) => out.push(n),
        ExprKind::List(items) | ExprKind::Tuple(items) => {
            items.iter().for_each(|i| names_in(i, out));
        }
        ExprKind::Slice(parts) => parts.iter().flatten().for_each(|i| names_in(i, out)),
        ExprKind::Unary { operand, .. } => names_in(operand, out),
        ExprKind::Binary { left, right, .. } => {
            names_in(left, out);
            names_in(right, out);
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => {
            names_in(then, out);
            names_in(cond, out);
            names_in(otherwise, out);
        }
        ExprKind::Call { func, args } => {
            names_in(func, out);
            args.iter().for_each(|a| names_in(&a.value, out));
        }
        ExprKind::Index { obj, index } => {
            names_in(obj, out);
            names_in(index, out);
        }
        ExprKind::Attribute { obj, .. } => names_in(obj, out),
        _ => {}
    }
}

fn is_range(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::Call { func, .. } if matches!(&func.kind, ExprKind::Name(n) if n == "range"))
}

fn pattern_names(p: &PatternKind) -> Vec<String> {
    match p {
        PatternKind::Name(n) => vec![n.clone()],
        PatternKind::Variant { bindings, .. } => bindings.iter().flatten().cloned().collect(),
        _ => vec![],
    }
}

struct Analysis<'c, 'm> {
    c: &'c RaceChecker<'m>,
    seeds: &'c HashSet<String>,
    loop_var: Option<&'c str>,
    tainted: HashSet<String>,
    io: bool,
    shared: bool,
    errors: Vec<Diagnostic>,
    /// The outer lists written as `out[i]`.
    slots: HashSet<String>,
}

impl<'c, 'm> Analysis<'c, 'm> {
    fn new(c: &'c RaceChecker<'m>, seeds: &'c HashSet<String>, loop_var: Option<&'c str>) -> Self {
        Analysis {
            c,
            seeds,
            loop_var,
            tainted: seeds.clone(),
            io: false,
            shared: false,
            errors: Vec::new(),
            slots: HashSet::new(),
        }
    }

    fn par(&self) -> bool {
        self.loop_var.is_some()
    }

    // ---- taint ----

    fn taint(&mut self, stmts: &[Stmt]) {
        loop {
            let before = self.tainted.len();
            self.taint_block(stmts);
            if self.tainted.len() == before {
                break;
            }
        }
    }

    fn mentions(&self, e: &Expr) -> bool {
        let mut names = Vec::new();
        names_in(e, &mut names);
        names.iter().any(|n| self.tainted.contains(*n))
    }

    fn taint_block(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match &s.kind {
                StmtKind::Assign { target, value, .. }
                | StmtKind::AugAssign { target, value, .. } => {
                    if let ExprKind::Name(n) = &target.kind
                        && self.mentions(value)
                    {
                        self.tainted.insert(n.clone());
                    }
                }
                StmtKind::If { body, orelse, .. } => {
                    self.taint_block(body);
                    self.taint_block(orelse);
                }
                StmtKind::While { body, .. } => self.taint_block(body),
                StmtKind::For {
                    var,
                    iterable,
                    body,
                    parallel,
                    ..
                } => {
                    if *parallel && self.par() {
                        continue; // checked as a loop of its own
                    }
                    if !is_range(iterable) && self.mentions(iterable) {
                        self.tainted.insert(var.clone());
                    }
                    self.taint_block(body);
                }
                StmtKind::Match { subject, cases } => {
                    for case in cases {
                        if self.mentions(subject) {
                            self.tainted.extend(pattern_names(&case.pattern.kind));
                        }
                        self.taint_block(&case.body);
                    }
                }
                StmtKind::Comptime(body) | StmtKind::With { body, .. } => self.taint_block(body),
                _ => {}
            }
        }
    }

    // ---- the lists the loop writes ----

    /// Is `e` an outer list at the loop variable, `out[i]`? Then the list's name.
    fn slot<'e>(&self, e: &'e Expr) -> Option<&'e str> {
        if self.par()
            && let ExprKind::Index { obj, index } = &e.kind
            && let ExprKind::Name(o) = &obj.kind
            && self.seeds.contains(o)
            && matches!(self.c.ty(obj), Some(Type::List(_)))
            && matches!(&index.kind, ExprKind::Name(i) if Some(i.as_str()) == self.loop_var)
        {
            return Some(o);
        }
        None
    }

    fn find_slots(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match &s.kind {
                StmtKind::Assign { target, .. } | StmtKind::AugAssign { target, .. } => {
                    if let Some(o) = self.slot(target) {
                        self.slots.insert(o.to_string());
                    }
                }
                StmtKind::If { body, orelse, .. } => {
                    self.find_slots(body);
                    self.find_slots(orelse);
                }
                StmtKind::While { body, .. }
                | StmtKind::For { body, .. }
                | StmtKind::With { body, .. }
                | StmtKind::Comptime(body) => self.find_slots(body),
                StmtKind::Match { cases, .. } => {
                    for case in cases {
                        self.find_slots(&case.body);
                    }
                }
                _ => {}
            }
        }
    }

    // ---- events ----

    fn report(&mut self, code: &'static str, span: Span, label: String) {
        if self.par() {
            let (title, help) = if code == "E0415" {
                (RACE, RACE_HELP)
            } else {
                (NOT_ALLOWED, NOT_ALLOWED_HELP)
            };
            self.errors
                .push(Diagnostic::new(code, title, span, label, help));
        }
    }

    fn is_const(&self, e: &Expr) -> bool {
        let mut names = Vec::new();
        names_in(e, &mut names);
        names.iter().any(|n| self.c.consts.contains(*n))
    }

    /// A write through `root` (a field, an item, a changing method, a changing call).
    fn write(&mut self, root: &Expr, span: Span, label: String) {
        if self.is_const(root) {
            self.io = true;
            self.report("E0415", span, label);
        } else if self.mentions(root) {
            self.shared = true;
            self.report("E0415", span, label);
        }
    }

    fn input_output(&mut self, span: Span) {
        self.io = true;
        self.report(
            "E0415",
            span,
            "input and output cannot run in parallel".to_string(),
        );
    }

    // ---- the walk ----

    fn block(&mut self, stmts: &[Stmt], depth: usize) {
        for s in stmts {
            self.stmt(s, depth);
        }
    }

    fn stmt(&mut self, s: &Stmt, depth: usize) {
        match &s.kind {
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::Assign { target, value, .. } | StmtKind::AugAssign { target, value, .. } => {
                self.expr(value);
                self.assign_target(target);
            }
            StmtKind::Return(value) => {
                self.report(
                    "E0416",
                    s.span,
                    "`return` cannot leave a loop whose iterations run in parallel".to_string(),
                );
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            StmtKind::Break => {
                if depth == 0 {
                    self.report(
                        "E0416",
                        s.span,
                        "`break` cannot stop a loop whose iterations run in parallel".to_string(),
                    );
                }
            }
            StmtKind::If { cond, body, orelse } => {
                self.expr(cond);
                self.block(body, depth);
                self.block(orelse, depth);
            }
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body, depth + 1);
            }
            StmtKind::For {
                iterable,
                body,
                parallel,
                ..
            } => {
                self.expr(iterable);
                if !(*parallel && self.par()) {
                    self.block(body, depth + 1);
                }
            }
            StmtKind::Match { subject, cases } => {
                self.expr(subject);
                for case in cases {
                    self.block(&case.body, depth);
                }
            }
            StmtKind::Comptime(body) | StmtKind::With { body, .. } => self.block(body, depth),
            StmtKind::Pass | StmtKind::Continue => {}
        }
    }

    fn assign_target(&mut self, target: &Expr) {
        match &target.kind {
            ExprKind::Name(n) => {
                if self.par() && Some(n.as_str()) == self.loop_var {
                    self.report(
                        "E0415",
                        target.span,
                        "the loop variable cannot be assigned in a `par for`".to_string(),
                    );
                } else if self.par() && self.seeds.contains(n) {
                    self.report(
                        "E0415",
                        target.span,
                        format!("`{n}` is declared outside the `par for`"),
                    );
                }
                return;
            }
            ExprKind::Index { obj, index } => {
                self.receiver(obj);
                self.expr(index);
                if self.slot(target).is_some() {
                    return; // out[i]: each iteration writes its own item
                }
            }
            ExprKind::Attribute { obj, .. } => self.receiver(obj),
            _ => {}
        }
        let mut root = target;
        while let ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } = &root.kind {
            root = obj;
        }
        self.write(root, target.span, WRITE.to_string());
    }

    /// The object that is written through: a plain name is judged by the write itself.
    fn receiver(&mut self, e: &Expr) {
        if !matches!(e.kind, ExprKind::Name(_)) {
            self.expr(e);
        }
    }

    /// `str(xs)` and `print(xs)`, where something in `xs` is an object of Python: that calls it.
    fn shows_objects(&self, e: &Expr) -> bool {
        let ExprKind::Call { func, args } = &e.kind else {
            return false;
        };
        let inside = |name: &str| match self.c.objects.contains(name) {
            true => vec![PY],
            false => vec![],
        };
        let holds = |a: &scepter_syntax::ast::Arg| {
            let t = self.c.ty(&a.value);
            t.is_some_and(|t| t.holds_object(&inside))
        };
        matches!(&func.kind, ExprKind::Name(n) if n == "str" || n == "print")
            && args.iter().any(holds)
    }

    fn expr(&mut self, e: &Expr) {
        if self.slot(e).is_some() {
            return;
        }
        if self.c.ty(e) == Some(&PY) || self.shows_objects(e) {
            // One error is enough for `np.linalg.norm(x)`.
            self.io = true;
            self.report(
                "E0415",
                e.span,
                "Python does one thing at a time: use it before or after the loop".to_string(),
            );
            return;
        }
        match &e.kind {
            ExprKind::Name(n) => {
                if self.slots.contains(n) {
                    self.report(
                        "E0415",
                        e.span,
                        format!(
                            "other iterations write `{n}`: only its item at the loop variable may \
                             be read"
                        ),
                    );
                }
            }
            ExprKind::Call { func, args } => {
                self.call(e, func, args);
                match &func.kind {
                    ExprKind::Attribute { obj, .. } => self.receiver(obj),
                    // The length does not change.
                    ExprKind::Name(n) if n == "len" && args.len() == 1 => {
                        self.receiver(&args[0].value);
                        return;
                    }
                    _ => {}
                }
                for a in args {
                    self.expr(&a.value);
                }
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                items.iter().for_each(|i| self.expr(i));
            }
            ExprKind::Slice(parts) => parts.iter().flatten().for_each(|i| self.expr(i)),
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.expr(then);
                self.expr(cond);
                self.expr(otherwise);
            }
            ExprKind::Index { obj, index } => {
                self.expr(obj);
                self.expr(index);
            }
            ExprKind::Attribute { obj, .. } => self.expr(obj),
            _ => {}
        }
    }

    fn call(&mut self, e: &Expr, func: &Expr, args: &[scepter_syntax::ast::Arg]) {
        match &func.kind {
            ExprKind::Name(name) => {
                if self.c.funcs.contains_key(name) {
                    self.user_call(e, name, None, args);
                } else if let ("vec_store", [to, ..]) = (name.as_str(), args) {
                    self.write(&to.value, e.span, WRITE.to_string());
                } else if name == "print" || IO_INTRINSICS.contains(&name.as_str()) {
                    self.input_output(e.span);
                }
            }
            ExprKind::Attribute { obj, name, .. } => match self.c.ty(obj) {
                Some(Type::Struct(s)) => {
                    let key = format!("{s}.{name}");
                    if self.c.funcs.contains_key(&key) {
                        self.user_call(e, &key, Some(obj), args);
                    }
                }
                Some(Type::List(_)) if LIST_WRITES.contains(&name.as_str()) => {
                    self.write(obj, e.span, WRITE.to_string())
                }
                Some(Type::Dict(..) | Type::Set(_)) if MAP_WRITES.contains(&name.as_str()) => {
                    self.write(obj, e.span, WRITE.to_string())
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn user_call(
        &mut self,
        e: &Expr,
        key: &str,
        receiver: Option<&Expr>,
        call_args: &[scepter_syntax::ast::Arg],
    ) {
        let s = self.c.summaries[key].clone();
        if s.io {
            self.input_output(e.span);
            return;
        }
        let params = &self.c.funcs[key].params;
        let mut args: Vec<Option<&Expr>> = vec![None; params.len()];
        let mut k = 0;
        if let Some(r) = receiver {
            if !args.is_empty() {
                args[0] = Some(r);
            }
            k = 1;
        }
        for a in call_args {
            let index = match &a.name {
                Some(n) => params.iter().position(|p| p == n).unwrap_or(k),
                None => k,
            };
            if a.name.is_none() {
                k += 1;
            }
            if index < args.len() {
                args[index] = Some(&a.value);
            }
        }
        for i in &s.muts {
            if let Some(Some(arg)) = args.get(*i)
                && (self.is_const(arg) || self.mentions(arg))
            {
                self.write(
                    arg,
                    e.span,
                    format!("`{key}` changes data that other iterations can reach"),
                );
                return;
            }
        }
    }
}

struct RaceChecker<'m> {
    funcs: &'m HashMap<String, Func<'m>>,
    consts: &'m HashSet<String>,
    types: &'m [Option<Type>],
    /// The structs and enums that can have an object of Python in them.
    objects: &'m HashSet<String>,
    summaries: HashMap<String, Summary>,
}

impl<'m> RaceChecker<'m> {
    fn new(
        funcs: &'m HashMap<String, Func<'m>>,
        consts: &'m HashSet<String>,
        types: &'m [Option<Type>],
        objects: &'m HashSet<String>,
    ) -> Self {
        RaceChecker {
            funcs,
            consts,
            types,
            objects,
            summaries: funcs
                .keys()
                .map(|k| (k.clone(), Summary::default()))
                .collect(),
        }
    }

    fn ty(&self, e: &Expr) -> Option<&Type> {
        self.types.get(e.id as usize).and_then(|t| t.as_ref())
    }

    fn summarize(&mut self) {
        let mut keys: Vec<&String> = self.funcs.keys().collect();
        keys.sort();
        let none = [String::new()];
        loop {
            let mut changed = false;
            for key in &keys {
                let f = &self.funcs[*key];
                let mut new = Summary::default();
                let params: &[String] = if f.params.is_empty() {
                    &none
                } else {
                    &f.params
                };
                for (i, p) in params.iter().enumerate() {
                    let seeds: HashSet<String> = if p.is_empty() {
                        HashSet::new()
                    } else {
                        HashSet::from([p.clone()])
                    };
                    let mut a = Analysis::new(self, &seeds, None);
                    a.taint(f.body);
                    a.block(f.body, 0);
                    new.io |= a.io;
                    if a.shared && !p.is_empty() {
                        new.muts.insert(i);
                    }
                }
                if self.summaries[*key] != new {
                    self.summaries.insert((*key).clone(), new);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    fn check_loop(&self, lp: &ParLoop) -> Vec<Diagnostic> {
        let StmtKind::For {
            var,
            iterable,
            body,
            ..
        } = &lp.stmt.kind
        else {
            return vec![];
        };
        let mut a = Analysis::new(self, &lp.outer, Some(var));
        if !is_range(iterable) && a.mentions(iterable) {
            a.tainted.insert(var.clone());
        }
        a.taint(body);
        a.find_slots(body);
        a.block(body, 0);
        a.errors
    }
}

/// For every function: does it do input or output, and does it contain a `par for` (itself or in what
/// it calls)?
pub fn effects(
    funcs: &HashMap<String, Func>,
    consts: &HashSet<String>,
    types: &[Option<Type>],
    objects: &HashSet<String>,
) -> HashMap<String, (bool, bool)> {
    let mut rc = RaceChecker::new(funcs, consts, types, objects);
    rc.summarize();
    let mut out: HashMap<String, (bool, bool)> = rc
        .summaries
        .iter()
        .map(|(k, s)| (k.clone(), (s.io, false)))
        .collect();
    loop {
        let mut changed = false;
        for (name, f) in funcs {
            if !out[name].1 && has_par(f.body, &rc, &out) {
                out.insert(name.clone(), (out[name].0, true));
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

fn has_par(stmts: &[Stmt], rc: &RaceChecker, known: &HashMap<String, (bool, bool)>) -> bool {
    let calls_par = |e: &Expr| {
        let mut found = false;
        scepter_syntax::ast::walk_expr(e, &mut |e| {
            if let ExprKind::Call { func, .. } = &e.kind {
                let key = match &func.kind {
                    ExprKind::Name(n) => Some(n.clone()),
                    ExprKind::Attribute { obj, name, .. } => match rc.ty(obj) {
                        Some(Type::Struct(s)) => Some(format!("{s}.{name}")),
                        _ => None,
                    },
                    _ => None,
                };
                found |= key.is_some_and(|k| known.get(&k).is_some_and(|e| e.1));
            }
        });
        found
    };
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Expr(e) | StmtKind::Return(Some(e)) => calls_par(e),
        StmtKind::Assign { target, value, .. } | StmtKind::AugAssign { target, value, .. } => {
            calls_par(target) || calls_par(value)
        }
        StmtKind::If { cond, body, orelse } => {
            calls_par(cond) || has_par(body, rc, known) || has_par(orelse, rc, known)
        }
        StmtKind::While { cond, body } => calls_par(cond) || has_par(body, rc, known),
        StmtKind::For {
            iterable,
            body,
            parallel,
            ..
        } => *parallel || calls_par(iterable) || has_par(body, rc, known),
        StmtKind::Match { subject, cases } => {
            calls_par(subject) || cases.iter().any(|c| has_par(&c.body, rc, known))
        }
        StmtKind::Comptime(body) | StmtKind::With { body, .. } => has_par(body, rc, known),
        _ => false,
    })
}

/// The E0415 and E0416 errors of every `par for` in `loops`.
pub fn check_races(
    funcs: &HashMap<String, Func>,
    consts: &HashSet<String>,
    types: &[Option<Type>],
    objects: &HashSet<String>,
    loops: &[ParLoop],
) -> Vec<Diagnostic> {
    if loops.is_empty() {
        return vec![];
    }
    let mut rc = RaceChecker::new(funcs, consts, types, objects);
    rc.summarize();
    loops.iter().flat_map(|lp| rc.check_loop(lp)).collect()
}
