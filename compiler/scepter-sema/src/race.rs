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

use crate::checker::NameKind;
use crate::types::{PY, Type};

const LIST_WRITES: [&str; 8] = [
    "append", "pop", "insert", "remove", "sort", "reverse", "clear", "extend",
];
const MAP_WRITES: [&str; 3] = ["add", "remove", "clear"];
const IO_INTRINSICS: [&str; 15] = [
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
    "__handle_open",
    "__handle_line",
    "__handle_put",
    "__handle_close",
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
    /// It changes what a variable at the top level holds.
    global: bool,
    muts: BTreeSet<usize>,
    /// The variables at the top level that it reads, itself or in what it calls.
    reads: BTreeSet<String>,
    /// It can put something of a constant or a variable at the top level into what it changes.
    has_global: bool,
    /// What it returns: something new, or something that others have too?
    returned: Held,
    /// The same for every parameter: what is returned if others have that argument.
    from_params: Vec<Held>,
}

/// Where data that several iterations can reach comes from. Both can be true.
const OUTER: u8 = 1; // from outside of the loop; in a function, from the parameter that is being looked at
const GLOBAL: u8 = 2; // from a constant or a variable at the top level

/// What a value has to do with such data. `t = [xs]` is a list of its own, and `t[0]` is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    /// It is the data itself.
    is: u8,
    /// It has some of it inside.
    has: u8,
}

impl Held {
    fn any(self) -> u8 {
        self.is | self.has
    }

    fn and(self, other: Held) -> Held {
        Held {
            is: self.is | other.is,
            has: self.has | other.has,
        }
    }

    /// A new value with this one in it.
    fn inside(self) -> Held {
        Held {
            is: 0,
            has: self.any(),
        }
    }

    /// Something that was in this one.
    fn part(self) -> Held {
        Held {
            is: self.any(),
            has: self.any(),
        }
    }
}

/// A function or method: its parameter names (`self` first) and body. For a struct, what its fields are if nobody
/// says so.
pub struct Func<'m> {
    pub params: Vec<String>,
    pub body: &'m [Stmt],
    pub defaults: Vec<&'m Expr>,
    pub is_struct: bool,
}

/// What the checker found out about the program.
pub struct Program<'m> {
    pub funcs: HashMap<String, Func<'m>>,
    pub consts: HashSet<String>,
    pub types: &'m [Option<Type>],
    pub names: &'m HashMap<u32, NameKind>,
    /// The structs and enums that can have an object of Python in them.
    pub objects: HashSet<String>,
    /// The structs and enums with something in them that can be changed.
    pub holders: HashSet<String>,
}

impl Program<'_> {
    /// Can a value of this type be changed, so that everybody who has it sees that? Texts, numbers and tensors cannot.
    fn changes(&self, t: &Type) -> bool {
        match t {
            Type::List(_) | Type::Dict(..) | Type::Set(_) | Type::Struct(_) => true,
            Type::Enum(_) | Type::Option(_) | Type::Result(..) => self.has_inside(t),
            _ => false,
        }
    }

    /// Can there be something in it that can be changed?
    fn has_inside(&self, t: &Type) -> bool {
        match t {
            Type::List(e) | Type::Option(e) => self.changes(e),
            Type::Dict(a, b) | Type::Result(a, b) => self.changes(a) || self.changes(b),
            Type::Struct(n) | Type::Enum(n) => self.holders.contains(n),
            _ => false,
        }
    }
}

/// A `par for` and the local variables visible where it starts.
pub struct ParLoop<'m> {
    pub stmt: &'m Stmt,
    pub outer: HashSet<String>,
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
    /// What the variables hold.
    held: HashMap<String, Held>,
    /// Variables that can have something in common: what is put into one of them may be in the others too.
    groups: Vec<BTreeSet<String>>,
    returned: Held,
    io: bool,
    global: bool,
    reads: BTreeSet<String>,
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
            held: HashMap::new(),
            groups: Vec::new(),
            returned: Held::default(),
            io: false,
            global: false,
            reads: BTreeSet::new(),
            shared: false,
            errors: Vec::new(),
            slots: HashSet::new(),
        }
    }

    fn par(&self) -> bool {
        self.loop_var.is_some()
    }

    // ---- who has what ----

    fn follow(&mut self, stmts: &[Stmt]) {
        loop {
            let before = (self.held.clone(), self.returned, self.groups.clone());
            self.follow_block(stmts);
            if (&before.0, before.1, &before.2) == (&self.held, self.returned, &self.groups) {
                break;
            }
        }
    }

    /// What `e` is and has, as far as it can be changed at all.
    fn held(&self, e: &Expr) -> Held {
        let mut h = self.held_by_form(e);
        if let Some(t) = self.c.ty(e) {
            if !self.c.p.changes(t) {
                h.is = 0;
            }
            if !self.c.p.has_inside(t) {
                h.has = 0;
            }
        }
        h
    }

    fn all(&self, items: &[&Expr]) -> Held {
        let items = items.iter().map(|e| self.held(e));
        items.fold(Held::default(), Held::and)
    }

    fn held_by_form(&self, e: &Expr) -> Held {
        match &e.kind {
            ExprKind::Name(n) => {
                let mut h = self.held.get(n).copied().unwrap_or_default();
                if self.seeds.contains(n) {
                    h = h.and(Held {
                        is: OUTER,
                        has: OUTER,
                    });
                }
                if self.c.p.names.get(&e.id) == Some(&NameKind::Top) || self.c.p.consts.contains(n)
                {
                    h = h.and(Held {
                        is: GLOBAL,
                        has: GLOBAL,
                    });
                }
                h
            }
            // `xs[1:3]` is a new list of the same items.
            ExprKind::Index { obj, index } if matches!(index.kind, ExprKind::Slice(_)) => {
                self.held(obj).inside()
            }
            ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } => self.held(obj).part(),
            ExprKind::Ternary {
                then, otherwise, ..
            } => self.held(then).and(self.held(otherwise)),
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                self.all(&items.iter().collect::<Vec<_>>()).inside()
            }
            ExprKind::Binary { left, right, .. } => self.all(&[left, right]).inside(),
            ExprKind::Call { func, args } => self.held_by_call(func, args),
            _ => Held::default(),
        }
    }

    fn held_by_call(&self, func: &Expr, args: &[scepter_syntax::ast::Arg]) -> Held {
        let values: Vec<&Expr> = args.iter().map(|a| &a.value).collect();
        match &func.kind {
            ExprKind::Name(name) if self.c.p.funcs.contains_key(name) => {
                let own = self.returns(name, None, args);
                match self.c.p.funcs[name].is_struct {
                    true => own.and(self.all(&values)).inside(),
                    false => own,
                }
            }
            ExprKind::Attribute { obj, name, .. } => match self.c.ty(obj) {
                Some(Type::Struct(s)) => {
                    let key = format!("{s}.{name}");
                    match self.c.p.funcs.contains_key(&key) {
                        true => self.returns(&key, Some(obj), args),
                        false => self.held(obj).and(self.all(&values)).part(),
                    }
                }
                Some(_) if ["copy", "keys", "values", "items"].contains(&name.as_str()) => {
                    self.held(obj).inside()
                }
                Some(_) => self.held(obj).and(self.all(&values)).part(),
                // `Shape.Many(xs)`
                None => self.all(&values).inside(),
            },
            // `Some(xs)`, `P(xs)` and everything else that is built in
            _ => self.all(&values).inside(),
        }
    }

    /// What a function of the program gives back.
    fn returns(
        &self,
        key: &str,
        receiver: Option<&Expr>,
        call_args: &[scepter_syntax::ast::Arg],
    ) -> Held {
        let s = &self.c.summaries[key];
        let mut out = s.returned;
        for (arg, from) in self
            .places(key, receiver, call_args)
            .iter()
            .zip(&s.from_params)
        {
            let Some(arg) = arg else { continue };
            let bits = self.held(arg).any();
            out = out.and(Held {
                is: if from.is != 0 { bits } else { 0 },
                has: if from.has != 0 { bits } else { 0 },
            });
        }
        out
    }

    /// The arguments of a call, each at its parameter.
    fn places<'e>(
        &self,
        key: &str,
        receiver: Option<&'e Expr>,
        call_args: &'e [scepter_syntax::ast::Arg],
    ) -> Vec<Option<&'e Expr>> {
        let params = &self.c.p.funcs[key].params;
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
        args
    }

    fn give(&mut self, name: &str, h: Held) {
        if h != Held::default() {
            let old = self.held.entry(name.to_string()).or_default();
            *old = old.and(h);
        }
    }

    /// The variables that `e` can have something in common with, so that a change here can be seen there.
    fn roots(&self, e: &Expr, out: &mut BTreeSet<String>) {
        if self.c.ty(e).is_some_and(|t| !self.c.p.changes(t)) {
            return;
        }
        match &e.kind {
            // What comes from outside of the loop is known to be shared.
            ExprKind::Name(n) => {
                let known = self.par() && self.seeds.contains(n);
                if !known && !self.c.p.consts.contains(n) {
                    out.insert(n.clone());
                }
            }
            ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } => self.roots(obj, out),
            ExprKind::Ternary {
                then, otherwise, ..
            } => {
                self.roots(then, out);
                self.roots(otherwise, out);
            }
            ExprKind::List(items) | ExprKind::Tuple(items) => {
                items.iter().for_each(|i| self.roots(i, out));
            }
            ExprKind::Binary { left, right, .. } => {
                self.roots(left, out);
                self.roots(right, out);
            }
            ExprKind::Call { func, args } => {
                let (key, receiver) = match &func.kind {
                    ExprKind::Name(n) => (n.clone(), None),
                    ExprKind::Attribute { obj, name, .. } => match self.c.ty(obj) {
                        Some(Type::Struct(s)) => (format!("{s}.{name}"), Some(&**obj)),
                        // `Shape.Many(xs)` has no object there.
                        None => (String::new(), None),
                        Some(_) => (String::new(), Some(&**obj)),
                    },
                    _ => (String::new(), None),
                };
                match self.c.p.funcs.get(&key) {
                    Some(f) if !f.is_struct => {
                        let from = &self.c.summaries[&key].from_params;
                        for (arg, from) in self.places(&key, receiver, args).iter().zip(from) {
                            if let Some(arg) = arg
                                && from.any() != 0
                            {
                                self.roots(arg, out);
                            }
                        }
                    }
                    _ => {
                        let args = args.iter().map(|a| &a.value);
                        receiver
                            .into_iter()
                            .chain(args)
                            .for_each(|a| self.roots(a, out));
                    }
                }
            }
            _ => {}
        }
    }

    /// From now on `name` and these values can have something in common.
    fn link(&mut self, name: &str, values: &[&Expr]) {
        let mut all = BTreeSet::new();
        values.iter().for_each(|e| self.roots(e, &mut all));
        if !all.is_empty() && !(self.par() && self.seeds.contains(name)) {
            all.insert(name.to_string());
            self.join(all);
        }
    }

    fn join(&mut self, mut all: BTreeSet<String>) {
        if all.len() < 2 {
            return;
        }
        for g in self
            .groups
            .extract_if(.., |g| !g.is_disjoint(&all))
            .collect::<Vec<_>>()
        {
            all.extend(g);
        }
        self.groups.push(all);
        self.groups.sort();
    }

    /// `values`, which hold `h`, are put into `target`: `target.x = value`, `target.append(value)`. Whatever `target` is a part of has
    /// them then, under each of its names.
    fn put(&mut self, target: &Expr, h: Held, values: &[&Expr]) {
        let mut names = BTreeSet::new();
        self.roots(target, &mut names);
        for g in &self.groups {
            if !g.is_disjoint(&names) {
                names.extend(g.iter().cloned());
            }
        }
        for n in &names {
            self.give(n, h.inside());
        }
        if !names.is_empty() {
            values.iter().for_each(|v| self.roots(v, &mut names));
            self.join(names);
        }
    }

    /// The calls in `e` that put something into something else.
    fn follow_expr(&mut self, e: &Expr) {
        scepter_syntax::ast::walk_expr(e, &mut |e| {
            let ExprKind::Call { func, args } = &e.kind else {
                return;
            };
            let (key, receiver) = match &func.kind {
                ExprKind::Name(n) => (n.clone(), None),
                ExprKind::Attribute { obj, name, .. } => match self.c.ty(obj) {
                    Some(Type::Struct(s)) => (format!("{s}.{name}"), Some(&**obj)),
                    _ => {
                        // `xs.append(x)`, `d.get_or(k, x)`
                        let values: Vec<&Expr> = args.iter().map(|a| &a.value).collect();
                        let h = self.all(&values);
                        self.put(obj, h, &values);
                        return;
                    }
                },
                _ => return,
            };
            self.follow_call(&key, receiver, args);
        });
    }

    /// A function that changes an argument can put any of the others into it, or something global.
    fn follow_call(
        &mut self,
        key: &str,
        receiver: Option<&Expr>,
        args: &[scepter_syntax::ast::Arg],
    ) {
        let Some(s) = self.c.summaries.get(key) else {
            return;
        };
        let places = self.places(key, receiver, args);
        let changed: Vec<&Expr> = s.muts.iter().filter_map(|i| *places.get(*i)?).collect();
        if changed.is_empty() {
            return;
        }
        let values: Vec<&Expr> = places.iter().flatten().copied().collect();
        let mut h = self.all(&values);
        if s.has_global {
            h.has |= GLOBAL;
        }
        for c in changed {
            self.put(c, h, &values);
        }
    }

    fn follow_block(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            match &s.kind {
                StmtKind::Assign { target, value, .. }
                | StmtKind::AugAssign { target, value, .. } => {
                    self.follow_expr(value);
                    self.follow_expr(target);
                    let h = self.held(value);
                    match &target.kind {
                        ExprKind::Name(n) => {
                            self.give(n, h);
                            self.link(n, &[value]);
                        }
                        ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } => {
                            self.put(obj, h, &[value]);
                        }
                        _ => {}
                    }
                }
                StmtKind::Expr(e) => self.follow_expr(e),
                StmtKind::Return(value) => {
                    if let Some(e) = value {
                        self.follow_expr(e);
                        self.returned = self.returned.and(self.held(e));
                    }
                }
                StmtKind::If { cond, body, orelse } => {
                    self.follow_expr(cond);
                    self.follow_block(body);
                    self.follow_block(orelse);
                }
                StmtKind::While { cond, body } => {
                    self.follow_expr(cond);
                    self.follow_block(body);
                }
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
                    self.follow_expr(iterable);
                    if !is_range(iterable) {
                        let h = self.held(iterable).part();
                        self.give(var, h);
                        self.link(var, &[iterable]);
                    }
                    self.follow_block(body);
                }
                StmtKind::Match { subject, cases } => {
                    self.follow_expr(subject);
                    let h = self.held(subject).part();
                    for case in cases {
                        for name in pattern_names(&case.pattern.kind) {
                            self.give(&name, h);
                            self.link(&name, &[subject]);
                        }
                        self.follow_block(&case.body);
                    }
                }
                StmtKind::With { context, var, body } => {
                    self.follow_expr(context);
                    if let Some(Type::Struct(s)) = self.c.ty(context) {
                        for m in ["__enter__", "__exit__"] {
                            self.follow_call(&format!("{s}.{m}"), Some(context), &[]);
                        }
                    }
                    if let Some((name, _)) = var {
                        let h = match self.c.ty(context) {
                            Some(Type::Struct(s)) => {
                                let key = format!("{s}.__enter__");
                                match self.c.p.funcs.contains_key(&key) {
                                    true => self.returns(&key, Some(context), &[]),
                                    false => self.held(context).part(),
                                }
                            }
                            _ => self.held(context).part(),
                        };
                        self.give(name, h);
                        self.link(name, &[context]);
                    }
                    self.follow_block(body);
                }
                StmtKind::Try { body, handler, .. } => {
                    self.follow_block(body);
                    self.follow_block(handler);
                }
                StmtKind::Comptime(body) => self.follow_block(body),
                StmtKind::Pass | StmtKind::Break | StmtKind::Continue => {}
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
                StmtKind::If { body, orelse, .. }
                | StmtKind::Try {
                    body,
                    handler: orelse,
                    ..
                } => {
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

    /// A write into `object`: a field, an item, a changing method. `deep`: or into something in it.
    fn write(&mut self, object: &Expr, deep: bool, span: Span, label: String) {
        if matches!(&object.kind, ExprKind::Name(n) if self.c.p.consts.contains(n)) {
            self.io = true;
            self.report("E0415", span, label);
            return;
        }
        let h = self.held(object);
        let bits = if deep { h.any() } else { h.is };
        self.global |= bits & GLOBAL != 0;
        self.shared |= bits & OUTER != 0;
        if bits != 0 {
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
            StmtKind::With { context, body, .. } => {
                self.expr(context);
                if let Some(Type::Struct(name)) = self.c.ty(context) {
                    for m in ["__enter__", "__exit__"] {
                        let key = format!("{name}.{m}");
                        let known = self.errors.len();
                        if self.c.p.funcs.contains_key(&key) {
                            self.user_call(context, &key, Some(context), &[]);
                        }
                        if self.errors.len() > known {
                            break; // one error is enough
                        }
                    }
                }
                self.block(body, depth);
            }
            StmtKind::Try { body, handler, .. } => {
                self.io = true;
                let label =
                    "`try` is for Python, which does one thing at a time: put it around the loop";
                self.report("E0415", s.span, label.to_string());
                self.block(body, depth);
                self.block(handler, depth);
            }
            StmtKind::Comptime(body) => self.block(body, depth),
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
        if let ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } = &target.kind {
            self.write(obj, false, target.span, WRITE.to_string());
        }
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
        let inside = |name: &str| match self.c.p.objects.contains(name) {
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
                match self.c.p.names.get(&e.id) {
                    Some(NameKind::Top) => {
                        self.reads.insert(n.clone());
                    }
                    // `grad(f)`: it is called sooner or later.
                    Some(NameKind::Func) if self.c.p.funcs.contains_key(n) => {
                        self.user_call(e, n, None, &[]);
                    }
                    _ => {}
                }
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
                if self.c.p.funcs.contains_key(name) {
                    self.user_call(e, name, None, args);
                } else if let ("vec_store", [to, ..]) = (name.as_str(), args) {
                    self.write(&to.value, false, e.span, WRITE.to_string());
                } else if name == "print" || IO_INTRINSICS.contains(&name.as_str()) {
                    self.input_output(e.span);
                }
            }
            ExprKind::Attribute { obj, name, .. } => match self.c.ty(obj) {
                Some(Type::Struct(s)) => {
                    let key = format!("{s}.{name}");
                    if self.c.p.funcs.contains_key(&key) {
                        self.user_call(e, &key, Some(obj), args);
                    }
                }
                Some(Type::List(_)) if LIST_WRITES.contains(&name.as_str()) => {
                    self.write(obj, false, e.span, WRITE.to_string())
                }
                Some(Type::Dict(..) | Type::Set(_)) if MAP_WRITES.contains(&name.as_str()) => {
                    self.write(obj, false, e.span, WRITE.to_string())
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
        if s.global {
            self.global = true;
            self.report(
                "E0415",
                e.span,
                format!("`{key}` changes data that other iterations can reach"),
            );
            return;
        }
        if let Some(n) = s.reads.iter().find(|n| self.slots.contains(*n)) {
            let label = format!("`{key}` reads `{n}`, which other iterations write");
            self.report("E0415", e.span, label);
            return;
        }
        self.reads.extend(s.reads);
        let args = self.places(key, receiver, call_args);
        for i in &s.muts {
            if let Some(Some(arg)) = args.get(*i)
                && self.held(arg).any() != 0
            {
                let label = format!("`{key}` changes data that other iterations can reach");
                self.write(arg, true, e.span, label);
                return;
            }
        }
    }
}

struct RaceChecker<'m> {
    p: &'m Program<'m>,
    summaries: HashMap<String, Summary>,
}

impl<'m> RaceChecker<'m> {
    fn new(p: &'m Program<'m>) -> Self {
        RaceChecker {
            p,
            summaries: p
                .funcs
                .keys()
                .map(|k| (k.clone(), Summary::default()))
                .collect(),
        }
    }

    fn ty(&self, e: &Expr) -> Option<&Type> {
        self.p.types.get(e.id as usize).and_then(|t| t.as_ref())
    }

    fn summarize(&mut self) {
        let mut keys: Vec<&String> = self.p.funcs.keys().collect();
        keys.sort();
        let none = [String::new()];
        loop {
            let mut changed = false;
            for key in &keys {
                let f = &self.p.funcs[*key];
                let mut new = Summary {
                    from_params: vec![Held::default(); f.params.len()],
                    ..Summary::default()
                };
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
                    a.follow(f.body);
                    a.block(f.body, 0);
                    for e in &f.defaults {
                        a.follow_expr(e);
                        a.expr(e);
                        a.returned = a.returned.and(a.held(e).inside());
                    }
                    let only = |h: Held, bit: u8| Held {
                        is: h.is & bit,
                        has: h.has & bit,
                    };
                    new.returned = new.returned.and(only(a.returned, GLOBAL));
                    let all = a.held.values().fold(a.returned, |x, y| x.and(*y));
                    new.has_global |= all.any() & GLOBAL != 0 || !a.reads.is_empty();
                    if !p.is_empty() {
                        new.from_params[i] = only(a.returned, OUTER);
                    }
                    new.io |= a.io;
                    new.global |= a.global;
                    new.reads.extend(a.reads);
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
        if !is_range(iterable) {
            let h = a.held(iterable).part();
            a.give(var, h);
        }
        a.follow(body);
        a.find_slots(body);
        a.block(body, 0);
        a.errors
    }
}

/// For every function: does it do input or output, does it change what a variable at the top level holds, and does it
/// contain a `par for` (itself or in what it calls)?
pub fn effects(p: &Program) -> HashMap<String, (bool, bool, bool)> {
    let mut rc = RaceChecker::new(p);
    rc.summarize();
    let mut out: HashMap<String, (bool, bool, bool)> = rc
        .summaries
        .iter()
        .map(|(k, s)| (k.clone(), (s.io, s.global, false)))
        .collect();
    loop {
        let mut changed = false;
        for (name, f) in &p.funcs {
            if !out[name].2 && has_par(f.body, &rc, &out) {
                out.insert(name.clone(), (out[name].0, out[name].1, true));
                changed = true;
            }
        }
        if !changed {
            return out;
        }
    }
}

fn has_par(stmts: &[Stmt], rc: &RaceChecker, known: &HashMap<String, (bool, bool, bool)>) -> bool {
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
                found |= key.is_some_and(|k| known.get(&k).is_some_and(|e| e.2));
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
        StmtKind::With { context, body, .. } => {
            let closes = match rc.ty(context) {
                Some(Type::Struct(s)) => ["__enter__", "__exit__"].iter().any(|m| {
                    let key = format!("{s}.{m}");
                    known.get(&key).is_some_and(|e| e.2)
                }),
                _ => false,
            };
            closes || calls_par(context) || has_par(body, rc, known)
        }
        StmtKind::Try { body, handler, .. } => {
            has_par(body, rc, known) || has_par(handler, rc, known)
        }
        StmtKind::Comptime(body) => has_par(body, rc, known),
        _ => false,
    })
}

/// The E0415 and E0416 errors of every `par for` in `loops`.
pub fn check_races(p: &Program, loops: &[ParLoop]) -> Vec<Diagnostic> {
    if loops.is_empty() {
        return vec![];
    }
    let mut rc = RaceChecker::new(p);
    rc.summarize();
    loops.iter().flat_map(|lp| rc.check_loop(lp)).collect()
}
