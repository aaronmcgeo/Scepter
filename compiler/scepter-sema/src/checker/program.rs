//! Statements at the top level of the file (DQ-75): the parser made a `main` of them, and functions can read its variables.

use scepter_syntax::ast::{walk_expr, walk_exprs, walk_stmts};

use super::*;

/// A variable at the top level.
#[derive(Clone)]
pub(super) struct Top {
    ty: Type,
    /// The number of the statement that gives it its first value.
    from: usize,
    line: usize,
}

/// Those that functions read, in the order of the program.
pub(super) fn shared(
    tops: &HashMap<String, Top>,
    reads: &HashMap<String, HashSet<String>>,
) -> Vec<(String, Type)> {
    let used: HashSet<&String> = reads.values().flatten().collect();
    let mut all: Vec<_> = tops.iter().filter(|(n, _)| used.contains(n)).collect();
    all.sort_by_key(|(n, t)| (t.from, (*n).clone()));
    all.into_iter()
        .map(|(n, t)| (n.clone(), t.ty.clone()))
        .collect()
}

/// The values of all `with` blocks.
fn contexts<'m>(stmts: &'m [Stmt], out: &mut Vec<&'m Expr>) {
    for s in stmts {
        match &s.kind {
            StmtKind::If { body, orelse, .. } => {
                contexts(body, out);
                contexts(orelse, out);
            }
            StmtKind::With { context, body, .. } => {
                out.push(context);
                contexts(body, out);
            }
            StmtKind::Try { body, handler, .. } => {
                contexts(body, out);
                contexts(handler, out);
            }
            StmtKind::While { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::Comptime(body) => contexts(body, out),
            StmtKind::Match { cases, .. } => {
                cases.iter().for_each(|c| contexts(&c.body, out));
            }
            _ => {}
        }
    }
}

/// The blocks below every `try:`.
fn tries<'m>(stmts: &'m [Stmt], out: &mut Vec<&'m [Stmt]>) {
    for s in stmts {
        match &s.kind {
            StmtKind::If { body, orelse, .. } => {
                tries(body, out);
                tries(orelse, out);
            }
            StmtKind::Try { body, handler, .. } => {
                out.push(body); // with all others in it
                tries(handler, out);
            }
            StmtKind::With { body, .. }
            | StmtKind::While { body, .. }
            | StmtKind::For { body, .. }
            | StmtKind::Comptime(body) => tries(body, out),
            StmtKind::Match { cases, .. } => {
                cases.iter().for_each(|c| tries(&c.body, out));
            }
            _ => {}
        }
    }
}

/// How often a variable is assigned.
pub(super) fn times(stmts: &[Stmt], name: &str) -> usize {
    let one = |s: &Stmt| match &s.kind {
        StmtKind::Assign { target, .. } | StmtKind::AugAssign { target, .. } => {
            usize::from(matches!(&target.kind, ExprKind::Name(n) if n == name))
        }
        StmtKind::If { body, orelse, .. } => times(body, name) + times(orelse, name),
        StmtKind::While { body, .. }
        | StmtKind::For { body, .. }
        | StmtKind::Comptime(body)
        | StmtKind::With { body, .. } => times(body, name),
        StmtKind::Try { body, handler, .. } => times(body, name) + times(handler, name),
        StmtKind::Match { cases, .. } => cases.iter().map(|c| times(&c.body, name)).sum(),
        _ => 0,
    };
    stmts.iter().map(one).sum()
}

impl<'m> Checker<'m> {
    fn program(&self) -> Option<Sig<'m>> {
        self.funcs.get("main").filter(|f| f.node.top_level).cloned()
    }

    /// Before all functions, because they need the types of its variables.
    pub(super) fn check_program(&mut self) {
        let Some(main) = self.program() else { return };
        self.check_function(&main, None);
        let types = self.scopes.swap_remove(0);
        for (from, s) in main.node.body.iter().enumerate() {
            if let StmtKind::Assign { target, .. } = &s.kind
                && let ExprKind::Name(name) = &target.kind
                && let Some(ty) = types.get(name)
            {
                let line = s.span.line;
                let ty = match ty {
                    // Another tensor can have another shape, and functions see whichever is there.
                    Type::Tensor { dtype, .. } if times(&main.node.body, name) > 1 => {
                        Type::Tensor {
                            dtype: *dtype,
                            dims: shapes::unknown(),
                        }
                    }
                    ty => ty.clone(),
                };
                let top = Top { ty, from, line };
                self.tops.entry(name.clone()).or_insert(top);
            }
        }
    }

    /// The type of a variable of the program that the current function may read.
    pub(super) fn read_top(&mut self, name: &str) -> Option<Type> {
        if self.current.is_empty() || self.own_names.contains(name) {
            return None;
        }
        let ty = self.tops.get(name)?.ty.clone();
        let reads = self.top_reads.entry(self.current.clone()).or_default();
        reads.insert(name.to_string());
        Some(ty)
    }

    /// The functions that are called or passed on in some statements, each with the place.
    fn uses(&self, stmts: &'m [Stmt]) -> Vec<(String, Span)> {
        let mut out = Vec::new();
        walk_stmts(stmts, &mut |e| self.use_of(e, &mut out));
        let mut all = Vec::new();
        contexts(stmts, &mut all);
        for c in all {
            if let Some(Some(Type::Struct(name))) = self.types.get(c.id as usize) {
                out.push((format!("{name}::__enter__"), c.span));
                out.push((format!("{name}::__exit__"), c.span));
            }
        }
        out
    }

    fn use_of(&self, e: &Expr, out: &mut Vec<(String, Span)>) {
        {
            let name = match self.calls.get(&e.id) {
                Some(CallKind::Func(f)) => f.clone(),
                // Its default values call functions too.
                Some(CallKind::Construct(name)) => format!("{name}::()"),
                Some(CallKind::Method {
                    struct_name,
                    method,
                }) => format!("{struct_name}::{method}"),
                Some(CallKind::Model { step, .. }) => step.clone(),
                Some(CallKind::Grad { func, .. }) => func.clone(),
                _ => match (&e.kind, self.names.get(&e.id)) {
                    (ExprKind::Name(n), Some(NameKind::Func)) => n.clone(),
                    _ => return,
                },
            };
            out.push((name, e.span));
        }
    }

    /// For every function and method, and for `Struct::()` with its default values, what it calls.
    fn who_calls_whom(&self) -> Vec<(String, Vec<(String, Span)>)> {
        let mut calls = Vec::new();
        for f in self.funcs.values() {
            calls.push((f.node.name.clone(), self.uses(&f.node.body)));
        }
        for s in self.structs.values() {
            let mut called = Vec::new();
            for value in self.default_values(&s.name) {
                walk_expr(value, &mut |e| self.use_of(e, &mut called));
            }
            calls.push((format!("{}::()", s.name), called));
            for (name, m) in &s.methods.entries {
                calls.push((format!("{}::{name}", s.name), self.uses(&m.node.body)));
            }
        }
        calls
    }

    /// Can this expression raise an exception of Python, without its parts and the functions they call?
    fn uses_python(&self, e: &Expr) -> bool {
        let inside = |name: &str| self.types_inside(name);
        // What a module prints is written by Python.
        let prints = |e: &Expr| {
            self.has_exports()
                && matches!(&e.kind, ExprKind::Name(n) if ["print", "__eprint", "__write"].contains(&n.as_str()))
        };
        let ty = self.types.get(e.id as usize).and_then(|t| t.as_ref());
        // `return x`, where `x` becomes an object of Python
        self.objects.contains(&e.id) || ty.is_some_and(|t| t.holds_object(&inside)) || prints(e)
    }

    /// `in_try`: the functions that a block below a `try:` calls, or that Python can call, and what those call, if an exception
    /// can come out of them. Python can always catch what a function raises that it calls.
    pub(super) fn find_in_try(&mut self) {
        let mut blocks = Vec::new();
        for f in self.funcs.values() {
            tries(&f.node.body, &mut blocks);
        }
        for s in self.structs.values() {
            for (_, m) in &s.methods.entries {
                tries(&m.node.body, &mut blocks);
            }
        }
        // Their arguments come from Python, and may not fit.
        let mut raises = self.given_away();
        if blocks.is_empty() && raises.is_empty() {
            return;
        }
        let calls: HashMap<String, Vec<(String, Span)>> =
            self.who_calls_whom().into_iter().collect();
        let mut next: Vec<String> = blocks
            .iter()
            .flat_map(|b| self.uses(b))
            .map(|u| u.0)
            .chain(raises.iter().cloned())
            .collect();
        while let Some(f) = next.pop() {
            if self.in_try.insert(f.clone()) {
                next.extend(calls.get(&f).into_iter().flatten().map(|u| u.0.clone()));
            }
        }
        let any = |stmts: &'m [Stmt]| {
            let mut found = false;
            walk_stmts(stmts, &mut |e| found |= self.uses_python(e));
            found
        };
        for f in self.funcs.values() {
            if any(&f.node.body) {
                raises.insert(f.node.name.clone());
            }
        }
        for s in self.structs.values() {
            let mut found = false;
            for value in self.default_values(&s.name) {
                walk_expr(value, &mut |e| found |= self.uses_python(e));
            }
            if found {
                raises.insert(format!("{}::()", s.name));
            }
            for (name, m) in &s.methods.entries {
                if any(&m.node.body) {
                    raises.insert(format!("{}::{name}", s.name));
                }
            }
        }
        loop {
            let before = raises.len();
            for (f, called) in &calls {
                if called.iter().any(|(g, _)| raises.contains(g)) {
                    raises.insert(f.clone());
                }
            }
            if raises.len() == before {
                break;
            }
        }
        self.in_try.retain(|f| raises.contains(f));
    }

    /// The functions that something else than the program can call: Python, which has got them as arguments.
    fn given_away(&self) -> HashSet<String> {
        let mut all: HashMap<u32, String> = HashMap::new();
        let mut derived: HashSet<u32> = HashSet::new();
        walk_exprs(self.module, &mut |e| match &e.kind {
            ExprKind::Name(n) if self.names.get(&e.id) == Some(&NameKind::Func) => {
                all.insert(e.id, n.clone());
            }
            ExprKind::Call { func, args } => {
                let grad = |n: &String| n == "grad" || n == "value_and_grad";
                if matches!(&func.kind, ExprKind::Name(n) if grad(n)) {
                    derived.extend(args.iter().map(|a| a.value.id));
                }
            }
            _ => {}
        });
        all.retain(|id, _| !derived.contains(id));
        all.into_values().collect()
    }

    /// A function must not read a variable before the line that gives it a value.
    pub(super) fn check_order(&mut self) {
        let Some(main) = self.program() else { return };
        if self.top_reads.is_empty() {
            return;
        }
        // What every function reads, also through others.
        let mut reads = self.top_reads.clone();
        let calls = self.who_calls_whom();
        loop {
            let mut changed = false;
            for (f, called) in &calls {
                for (g, _) in called {
                    let more = reads.get(g).cloned().unwrap_or_default();
                    let mine = reads.entry(f.clone()).or_default();
                    let before = mine.len();
                    mine.extend(more);
                    changed |= mine.len() > before;
                }
            }
            if !changed {
                break;
            }
        }
        let given = self.given_away();
        let any_time = |f: &String| f.ends_with("::__exit__") || given.contains(f);
        let exits = reads.iter().filter(|(f, _)| any_time(f));
        self.read_at_exit = exits.flat_map(|(_, names)| names.clone()).collect();
        let mut told = HashSet::new();
        for (at, s) in main.node.body.iter().enumerate() {
            for (f, span) in self.uses(std::slice::from_ref(s)) {
                let mut late: Vec<(String, usize)> = reads
                    .get(&f)
                    .into_iter()
                    .flatten()
                    .filter(|n| self.tops[*n].from >= at)
                    .map(|n| (n.clone(), self.tops[n].line))
                    .collect();
                late.sort();
                for (name, line) in late {
                    if told.insert(name.clone()) {
                        self.error(
                            "E0301",
                            format!("`{name}` has no value yet"),
                            span,
                            format!(
                                "`{}` reads it, and it gets its value in line {line}",
                                f.replace("::()", "").replace("::", ".")
                            ),
                            "put this line below that one",
                        );
                    }
                }
            }
        }
    }

    /// `with x as y:` (DQ-78): a struct with `__enter__` and `__exit__`, an object of Python, or `orb.step()`.
    pub(super) fn check_with(
        &mut self,
        context: &'m Expr,
        var: Option<&'m (String, Span)>,
        body: &'m [Stmt],
    ) {
        let step = matches!(&context.kind, ExprKind::Call { func, args }
            if args.is_empty() && matches!(&func.kind, ExprKind::Name(n) if n == "orb.step"));
        let entered = if step {
            self.set_type(context, NONE);
            NONE
        } else {
            match self.infer(context, None) {
                PY => PY,
                Type::Error => Type::Error,
                Type::Struct(name) => self.entered(context, &name),
                t @ (Type::Result(..) | Type::Option(_)) => {
                    let (what, case) = match t {
                        Type::Option(_) => ("an Option: it can be empty", "case Some(x):"),
                        _ => ("a Result: it can be an error", "case Ok(x):"),
                    };
                    self.error(
                        "E0407",
                        format!("`with` does not work with a value of type {t}"),
                        context.span,
                        format!("this is {what}"),
                        format!("take the value out first: `match` with `{case}`, and in it `with x:`"),
                    )
                }
                other => self.error(
                    "E0407",
                    format!("`with` does not work with a value of type {other}"),
                    context.span,
                    "",
                    "it needs a struct with the methods `__enter__` and `__exit__`, or an object of Python",
                ),
            }
        };
        self.scopes.push(HashMap::new());
        if let Some((name, span)) = var {
            if entered == NONE {
                let what = if step { "`orb.step()`" } else { "`__enter__`" };
                self.error(
                    "E0401",
                    format!("there is nothing that could be called `{name}`"),
                    *span,
                    format!("{what} gives nothing"),
                    "leave out the `as`",
                );
            }
            let ty = if entered == NONE {
                Type::Error
            } else {
                entered
            };
            self.declare_var(name, ty, *span);
        }
        self.check_statements(body);
        self.scopes.pop();
    }

    /// What `__enter__` of a struct gives.
    fn entered(&mut self, context: &'m Expr, name: &str) -> Type {
        let of = |m: &str| {
            let info = self.structs.get(name)?;
            info.methods.get(m).map(|s| s.sig.clone())
        };
        let shown = name.to_string();
        match (of("__enter__"), of("__exit__")) {
            (Some(a), Some(b)) if a.params.is_empty() && b.params.is_empty() && b.ret == NONE => {
                a.ret
            }
            (a, b) => {
                let label = match (a, b) {
                    (None, None) => format!("{shown} has no `__enter__` and no `__exit__`"),
                    (None, _) => format!("{shown} has no `__enter__`"),
                    (_, None) => format!("{shown} has no `__exit__`"),
                    _ => "they take only `self`, and `__exit__` returns nothing".to_string(),
                };
                self.error(
                    "E0407",
                    format!("`with` does not work with a value of type {shown}"),
                    context.span,
                    label,
                    "`def __enter__(self) -> T:` gives the value for `as`, and `def __exit__(self):` runs at the end of the block",
                )
            }
        }
    }
}
