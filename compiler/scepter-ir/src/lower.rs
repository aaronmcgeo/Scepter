//! Lowering: the checked AST to SIR.
//!
//! The lowering turns every nested expression into a sequence of instructions on locals, and every
//! structured statement into basic blocks and jumps. It reads the type of each expression and the
//! way each name, call and attribute was resolved from the checker's tables (`Checked`), so it
//! never repeats a lookup or a type decision.
//!
//! Evaluation order is the prototype's, because the compiled program must print exactly what the
//! interpreter prints:
//!
//! - operands left to right; `and`, `or` and `?:` evaluate only what they need;
//! - for `target = value` and `target += value` the *value* is evaluated first, then the parts of
//!   the target (`xs` and `i` in `xs[i] = value`);
//! - a call evaluates its receiver, then its arguments, left to right;
//! - struct fields without a value get their defaults, evaluated after all the arguments.

use std::collections::HashMap;

use scepter_sema::{AttrKind, CallKind, Checked, NameKind, Type};
use scepter_syntax::ast::{
    Arg, BinOp, Case, Expr, ExprKind, FuncDef, Item, Module, PatternKind, Stmt, StmtKind,
    StructDef, UnOp,
};
use scepter_syntax::source::Span;

use crate::heap::erase;
use crate::sir::{
    Block, BlockId, Buffer, Builtin, Const, EnumDef, Func, FuncId, Global, Inst, Local, LocalId,
    Program, Runs, StructDef as SirStruct, Term,
};

mod exports;
mod models;
mod python;
mod tensors;
mod tests;
mod tries;
mod with;

/// Lower a checked module to SIR.
pub fn lower(module: &Module, checked: &Checked) -> Program {
    Lowering::new(module, checked).run(None)
}

/// The same for a module for Python: what has `@export`, and no `main`.
pub fn lower_module(module: &Module, checked: &Checked, docs: Docs) -> Program {
    Lowering::new(module, checked).run(Some(docs))
}

/// The same for `scepter test`: a `main` that runs what has `@property_test`.
pub fn lower_tests(module: &Module, checked: &Checked) -> Program {
    let mut p = Lowering::new(module, checked);
    p.shared.is_test = true;
    p.run(None)
}

pub use exports::Docs;

/// Everything the function lowerings share (read-only).
struct Shared<'a> {
    checked: &'a Checked,
    /// "name" for functions, "Struct.method" for methods.
    func_ids: HashMap<String, FuncId>,
    /// Those that stop when Python raises something inside of a `try` (tries.rs).
    in_try: std::collections::HashSet<FuncId>,
    global_ids: HashMap<String, u32>,
    struct_asts: HashMap<String, &'a StructDef>,
    /// Outlined `par for` bodies and gradient functions, numbered after the functions of `func_ids`.
    extra: std::cell::RefCell<Vec<Func>>,
    /// The functions that walk models (`models.rs`).
    walks: std::cell::RefCell<HashMap<(models::Walk, Type), FuncId>>,
    /// The functions that Python can call (`python.rs`).
    callbacks: std::cell::RefCell<HashMap<String, FuncId>>,
    items: &'a [Item],
    /// Built for Python: nothing may end the process.
    is_module: bool,
    is_test: bool,
    /// The variables at the top level that functions read, as globals.
    top_ids: HashMap<String, u32>,
}

struct Lowering<'a> {
    module: &'a Module,
    shared: Shared<'a>,
}

impl<'a> Lowering<'a> {
    fn new(module: &'a Module, checked: &'a Checked) -> Self {
        let mut func_ids = HashMap::new();
        let mut struct_asts = HashMap::new();
        let mut next: FuncId = 0;
        // Free functions first, then methods, in file order. The first definition of a name wins
        // (a duplicate is a compile error and never gets here).
        for item in &module.items {
            if let Item::Func(f) = item {
                func_ids.entry(f.name.clone()).or_insert_with(|| {
                    next += 1;
                    next - 1
                });
            }
        }
        for item in &module.items {
            if let Item::Struct(s) = item {
                struct_asts.entry(s.name.clone()).or_insert(s);
            }
        }
        for item in &module.items {
            if let Item::Struct(s) = item
                && std::ptr::eq(struct_asts[&s.name], s)
            {
                for m in &s.methods {
                    func_ids
                        .entry(format!("{}::{}", s.name, m.name))
                        .or_insert_with(|| {
                            next += 1;
                            next - 1
                        });
                }
            }
        }
        let global_ids = checked
            .consts
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.clone(), i as u32))
            .collect();
        let first = checked.consts.len() as u32;
        let top_ids = (first..)
            .zip(&checked.tops)
            .map(|(i, (n, _))| (n.clone(), i))
            .collect();
        Lowering {
            module,
            shared: Shared {
                checked,
                in_try: checked
                    .in_try
                    .iter()
                    .filter_map(|n| func_ids.get(n).copied())
                    .collect(),
                func_ids,
                global_ids,
                struct_asts,
                extra: std::cell::RefCell::new(Vec::new()),
                walks: std::cell::RefCell::default(),
                callbacks: std::cell::RefCell::default(),
                items: &module.items,
                is_module: false,
                is_test: false,
                top_ids,
            },
        }
    }

    fn run(mut self, docs: Option<Docs>) -> Program {
        self.shared.is_module = docs.is_some();
        let checked = self.shared.checked;
        let structs = checked
            .structs
            .iter()
            .map(|s| SirStruct {
                name: s.name.clone(),
                fields: s.fields.clone(),
            })
            .chain(checked.records.iter().map(|(name, fields)| SirStruct {
                name: name.clone(),
                fields: fields.clone(),
            }))
            .map(|mut s| {
                for (_, t) in &mut s.fields {
                    *t = erase(t);
                }
                s
            })
            .collect();
        let enums = checked
            .enums
            .iter()
            .map(|e| EnumDef {
                name: e.name.clone(),
                variants: e
                    .variants
                    .iter()
                    .map(|(n, p)| (n.clone(), p.iter().map(erase).collect()))
                    .collect(),
            })
            .collect();

        // Constants: a plain literal is stored in the program; anything else is computed first.
        let mut const_asts = Vec::new();
        for item in &self.module.items {
            if let Item::Const(c) = item
                && checked.const_type(&c.name).is_some()
                && !const_asts
                    .iter()
                    .any(|x: &&scepter_syntax::ast::ConstDef| x.name == c.name)
            {
                const_asts.push(c);
            }
        }
        let globals: Vec<Global> = const_asts
            .iter()
            .map(|c| Global {
                name: c.name.clone(),
                ty: erase(checked.const_type(&c.name).unwrap_or(&Type::Error)),
                literal: literal_const(&c.value, checked),
                variable: false,
            })
            .chain(checked.tops.iter().map(|(name, ty)| Global {
                name: name.clone(),
                ty: erase(ty),
                literal: None,
                variable: true,
            }))
            .collect();

        // Functions, in the order of `func_ids`.
        let mut funcs: Vec<Option<Func>> = vec![None; self.shared.func_ids.len()];
        for item in &self.module.items {
            match item {
                Item::Func(f) => {
                    if let Some(&id) = self.shared.func_ids.get(&f.name)
                        && funcs[id as usize].is_none()
                    {
                        let sig = checked.func(&f.name).cloned();
                        if let Some(sig) = sig {
                            funcs[id as usize] = Some(FnLower::lower_func(
                                &self.shared,
                                &f.name,
                                f,
                                None,
                                &sig.params,
                                &sig.ret,
                            ));
                        }
                    }
                }
                Item::Struct(s) if std::ptr::eq(self.shared.struct_asts[&s.name], s) => {
                    let Some(info) = checked.struct_info(&s.name) else {
                        continue;
                    };
                    for m in &s.methods {
                        let key = format!("{}::{}", s.name, m.name);
                        if let Some(&id) = self.shared.func_ids.get(&key)
                            && funcs[id as usize].is_none()
                            && let Some(sig) = info.method(&m.name)
                        {
                            funcs[id as usize] = Some(FnLower::lower_func(
                                &self.shared,
                                &key,
                                m,
                                Some(&s.name),
                                &sig.params,
                                &sig.ret,
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        let top = |i: &Item| matches!(i, Item::Func(f) if f.top_level);
        let runs = self.module.items.iter().any(top);
        let exports = docs.map(|docs| exports::exports(&self.shared, &self.module.items, docs));
        let tests = self
            .shared
            .is_test
            .then(|| tests::tests(&self.shared, runs));
        let mut funcs: Vec<Func> = funcs.into_iter().flatten().collect();
        funcs.append(&mut self.shared.extra.borrow_mut());

        // The start-up function: computes every constant that is not a plain literal.
        let needs_init = globals.iter().any(|g| g.literal.is_none() && !g.variable);
        let init = if needs_init {
            let f = FnLower::lower_init(&self.shared, &const_asts);
            funcs.push(f);
            Some((funcs.len() - 1) as FuncId)
        } else {
            None
        };
        let main = self.shared.func_ids.get("main").copied();
        let main = tests.or(main).unwrap_or(0);
        Program {
            structs,
            enums,
            globals,
            funcs,
            init,
            main,
            exports,
            runs,
            kernels: vec![],
            counted: Vec::new(),
            profile: Vec::new(),
        }
    }
}

/// A constant whose value is a plain literal (possibly negated), with the type the checker chose.
fn literal_const(e: &Expr, checked: &Checked) -> Option<Const> {
    match &e.kind {
        ExprKind::Int { value, .. } => Some(int_or_float(*value as i128, checked.ty(e))),
        ExprKind::Float { value, .. } => Some(Const::Float(*value)),
        ExprKind::Bool(b) => Some(Const::Bool(*b)),
        ExprKind::Str(s) => Some(Const::Str(s.clone())),
        ExprKind::Unary {
            op: UnOp::Neg,
            operand,
        } => match &operand.kind {
            ExprKind::Int { value, .. } => Some(int_or_float(-(*value as i128), checked.ty(e))),
            ExprKind::Float { value, .. } => Some(Const::Float(-*value)),
            _ => None,
        },
        _ => None,
    }
}

/// An integer literal is a float when the checker decided so.
fn int_or_float(v: i128, ty: &Type) -> Const {
    if ty.is_float() {
        Const::Float(v as f64)
    } else {
        Const::Int(v)
    }
}

/// How a loop's `break` and `continue` jump.
struct LoopTargets {
    break_to: BlockId,
    continue_to: BlockId,
    /// How many `with` blocks were open where it starts.
    withs: usize,
    tries: usize,
}

type Scopes = Vec<HashMap<String, LocalId>>;

struct FnLower<'a> {
    sh: &'a Shared<'a>,
    locals: Vec<Local>,
    blocks: Vec<(Vec<Inst>, Option<Term>)>,
    cur: BlockId,
    scopes: Vec<HashMap<String, LocalId>>,
    loops: Vec<LoopTargets>,
    /// In an outlined `par for` body: the enclosing function's scopes and local types. A name found
    /// there becomes a parameter of the body (a capture), recorded as (outer local, parameter).
    outer: Option<(Scopes, Vec<Type>)>,
    captures: Vec<(LocalId, LocalId)>,
    /// The name of the argument of an exported function that is being converted.
    label: Option<LocalId>,
    /// The body of the program itself: some of its variables are globals too.
    is_program: bool,
    /// See `lend`.
    nothing: HashMap<String, LocalId>,
    /// The `with` blocks that are open: what they were entered with.
    withs: Vec<LocalId>,
    /// `try` (lower/tries.rs).
    tries: tries::Tries,
}

impl<'a> FnLower<'a> {
    fn new(sh: &'a Shared<'a>) -> Self {
        FnLower {
            sh,
            locals: Vec::new(),
            blocks: vec![(Vec::new(), None)],
            cur: 0,
            scopes: vec![HashMap::new()],
            loops: Vec::new(),
            outer: None,
            captures: Vec::new(),
            label: None,
            is_program: false,
            nothing: HashMap::new(),
            withs: Vec::new(),
            tries: tries::Tries::default(),
        }
    }

    fn lower_func(
        sh: &'a Shared<'a>,
        name: &str,
        node: &'a FuncDef,
        owner: Option<&str>,
        param_types: &[Type],
        ret: &Type,
    ) -> Func {
        let mut fl = FnLower::new(sh);
        let mut params = Vec::new();
        let mut src_params = node.params.as_slice();
        if let Some(owner) = owner {
            let id = fl.var("self", Type::Struct(owner.to_string()));
            params.push(id);
            src_params = if src_params.is_empty() {
                src_params
            } else {
                &src_params[1..]
            };
        }
        let mut at = Vec::new();
        for (p, ty) in src_params.iter().zip(param_types) {
            let ty = if matches!(ty, Type::Tensor { .. }) {
                ty.clone()
            } else {
                erase(ty)
            };
            params.push(fl.var(&p.name, ty));
            at.push((params[params.len() - 1], p.span));
        }
        fl.tries.raises = sh.checked.in_try.contains(name).then(|| erase(ret));
        fl.is_program = node.top_level;
        fl.enter(&at);
        if node.top_level {
            fl.make_nothing();
        }
        fl.stmts(&node.body);
        fl.finish_function(ret);
        fl.into_func(name, params, erase(ret), node.span)
    }

    fn lower_init(sh: &'a Shared<'a>, consts: &[&'a scepter_syntax::ast::ConstDef]) -> Func {
        let mut fl = FnLower::new(sh);
        for c in consts {
            let g = sh.global_ids[&c.name];
            if literal_const(&c.value, sh.checked).is_none() {
                let v = fl.expr(&c.value);
                fl.emit(Inst::StoreGlobal { id: g, src: v });
            }
        }
        fl.finish_function(&Type::Prim(scepter_sema::Prim::None));
        let span = consts.first().map(|c| c.span).unwrap_or_default();
        fl.into_func(
            "__init",
            Vec::new(),
            Type::Prim(scepter_sema::Prim::None),
            span,
        )
    }

    fn finish_function(&mut self, ret: &Type) {
        if self.blocks[self.cur as usize].1.is_none() {
            let term = if ret.is_none() {
                Term::Return(None)
            } else {
                Term::Unreachable
            };
            self.blocks[self.cur as usize].1 = Some(term);
        }
    }

    fn into_func(self, name: &str, params: Vec<LocalId>, ret: Type, span: Span) -> Func {
        Func {
            name: name.to_string(),
            params,
            ret,
            locals: self.locals,
            par_body: self.outer.is_some(),
            runs: Runs::Loop,
            fast_loops: Vec::new(),
            grad_of: None,
            blocks: self
                .blocks
                .into_iter()
                .map(|(insts, term)| Block {
                    insts,
                    term: term.unwrap_or(Term::Unreachable),
                    origin: None,
                })
                .collect(),
            span,
        }
    }

    // ---- building blocks ----

    fn temp(&mut self, ty: Type) -> LocalId {
        self.locals.push(Local {
            name: String::new(),
            ty,
            is_temp: true,
        });
        (self.locals.len() - 1) as LocalId
    }

    /// A new variable, visible in the innermost scope.
    fn var(&mut self, name: &str, ty: Type) -> LocalId {
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            is_temp: false,
        });
        let id = (self.locals.len() - 1) as LocalId;
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), id);
        }
        id
    }

    fn lookup(&mut self, name: &str) -> Option<LocalId> {
        if let Some(id) = self.scopes.iter().rev().find_map(|s| s.get(name).copied()) {
            return Some(id);
        }
        // In a `par for` body, a variable of the enclosing function becomes a parameter.
        let (scopes, types) = self.outer.as_ref()?;
        let outer_id = scopes.iter().rev().find_map(|s| s.get(name).copied())?;
        let ty = erase(&types[outer_id as usize]);
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            is_temp: false,
        });
        let id = (self.locals.len() - 1) as LocalId;
        self.scopes[0].insert(name.to_string(), id);
        self.captures.push((outer_id, id));
        Some(id)
    }

    fn new_block(&mut self) -> BlockId {
        self.blocks.push((Vec::new(), None));
        (self.blocks.len() - 1) as BlockId
    }

    fn emit(&mut self, inst: Inst) {
        let raises = self.can_raise(&inst);
        self.blocks[self.cur as usize].0.push(inst);
        if raises {
            self.look_for_exception();
        }
    }

    /// End the current block. Code that follows (dead code after a `return`, say) goes into a fresh
    /// block, which the dead-block pass removes.
    fn terminate(&mut self, term: Term) {
        let slot = &mut self.blocks[self.cur as usize].1;
        if slot.is_none() {
            *slot = Some(term);
        }
        self.cur = self.new_block();
    }

    /// End the current block with a jump to `target` and continue in `next`.
    fn jump_to(&mut self, target: BlockId, next: BlockId) {
        let slot = &mut self.blocks[self.cur as usize].1;
        if slot.is_none() {
            *slot = Some(Term::Jump(target));
        }
        self.cur = next;
    }

    fn branch(&mut self, cond: LocalId, then_block: BlockId, else_block: BlockId) {
        let slot = &mut self.blocks[self.cur as usize].1;
        if slot.is_none() {
            *slot = Some(Term::Branch {
                cond,
                then_block,
                else_block,
            });
        }
    }

    /// The type of `e`. A tensor keeps its shape; tensors inside other types do not.
    fn ty(&self, e: &Expr) -> Type {
        match self.sh.checked.ty(e) {
            t @ Type::Tensor { .. } => t.clone(),
            t => erase(t),
        }
    }

    fn local_ty(&self, id: LocalId) -> Type {
        self.locals[id as usize].ty.clone()
    }

    fn konst(&mut self, ty: Type, value: Const) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Const { dst, value });
        dst
    }

    fn bool_ty() -> Type {
        Type::Prim(scepter_sema::Prim::Bool)
    }

    fn i64_ty() -> Type {
        Type::Prim(scepter_sema::Prim::I64)
    }

    // ---- statements ----

    fn stmts(&mut self, stmts: &'a [Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn block(&mut self, stmts: &'a [Stmt]) {
        self.scopes.push(HashMap::new());
        self.stmts(stmts);
        self.scopes.pop();
    }

    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::Expr(e) => {
                self.expr(e);
            }
            StmtKind::Assign { target, value, .. } => {
                self.assign(target, value);
                self.share(target);
            }
            StmtKind::AugAssign { op, target, value } => {
                self.aug_assign(s.span, *op, target, value);
                self.share(target);
            }
            StmtKind::Pass => {}
            StmtKind::Break => {
                if let Some(l) = self.loops.last() {
                    let (t, withs, tries) = (l.break_to, l.withs, l.tries);
                    self.leave(withs, tries, s.span);
                    self.terminate(Term::Jump(t));
                }
            }
            StmtKind::Continue => {
                if let Some(l) = self.loops.last() {
                    let (t, withs, tries) = (l.continue_to, l.withs, l.tries);
                    self.leave(withs, tries, s.span);
                    self.terminate(Term::Jump(t));
                }
            }
            StmtKind::Return(value) => {
                let v = value.as_ref().map(|e| self.expr(e));
                self.leave(0, 0, s.span);
                self.terminate(Term::Return(v));
            }
            StmtKind::If { cond, body, orelse } => self.if_stmt(cond, body, orelse),
            StmtKind::While { cond, body } => self.while_stmt(cond, body),
            StmtKind::For {
                var,
                iterable,
                body,
                parallel,
                ..
            } => {
                if !(*parallel && self.par_for(var, iterable, body)) {
                    self.for_stmt(var, iterable, body);
                }
            }
            StmtKind::Match { subject, cases } => self.match_stmt(s, subject, cases),
            StmtKind::Comptime(body) => self.block(body),
            StmtKind::With { context, var, body } => {
                self.with_block(s.span, context, var.as_ref(), body)
            }
            StmtKind::Try { body, var, handler } => {
                self.try_block(s.span, body, var.as_ref(), handler)
            }
        }
    }

    /// Before a text or a tensor at the top level is changed in its place: the second reference, for functions, would make it a
    /// copy every time. `share` follows right after the change. Only what is in `read_at_exit` could look in between.
    fn lend(&mut self, target: &Expr) {
        let ExprKind::Name(name) = &target.kind else {
            return;
        };
        if self.is_program
            && let Some(&id) = self.sh.top_ids.get(name)
            && let Some(&var) = self.scopes[0].get(name)
            && self.lookup(name) == Some(var)
            && !self.sh.checked.read_at_exit.contains(name)
            && let Some(&src) = self.nothing.get(name)
        {
            self.emit(Inst::StoreGlobal { id, src });
        }
    }

    /// For `lend`: an empty text and an empty tensor, made once.
    fn make_nothing(&mut self) {
        use scepter_sema::Prim;
        let sh = self.sh;
        for (name, ty) in &sh.checked.tops {
            let ty = erase(ty);
            let src = match &ty {
                Type::Prim(Prim::Str) => self.konst(ty, Const::Str(String::new())),
                Type::Tensor {
                    dtype: Prim::F32 | Prim::F64 | Prim::I32 | Prim::I64,
                    ..
                } => self.tensor_op("zeros", ty, vec![], vec![], Span::default()),
                _ => continue,
            };
            self.nothing.insert(name.clone(), src);
        }
    }

    /// After an assignment at the top level: functions see the new value. (`x[i] = 0.0` makes another tensor too.)
    fn share(&mut self, target: &Expr) {
        let mut root = target;
        while let ExprKind::Index { obj, .. } = &root.kind {
            root = obj;
        }
        let ExprKind::Name(name) = &root.kind else {
            return;
        };
        if !self.is_program {
            return;
        }
        // Not a variable of an inner block that has the same name.
        if let Some(&id) = self.sh.top_ids.get(name)
            && let Some(&src) = self.scopes[0].get(name)
            && self.lookup(name) == Some(src)
            && (std::ptr::eq(root, target) || self.is_tensor(src))
        {
            self.emit(Inst::StoreGlobal { id, src });
        }
    }

    fn assign(&mut self, target: &'a Expr, value: &'a Expr) {
        let into_object = match &target.kind {
            ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } => {
                self.ty(obj) == Type::Prim(scepter_sema::Prim::Py)
            }
            _ => false,
        };
        let v = match into_object {
            true => self.py_arg(value),
            false => self.expr(value), // the value first, like the prototype
        };
        match &target.kind {
            ExprKind::Name(name) => {
                let ty = self.ty(target);
                let var = match self.lookup(name) {
                    Some(id) => id,
                    None => {
                        // The shape of a variable can change when it is assigned again.
                        self.var(name, erase(&ty))
                    }
                };
                self.emit(Inst::Copy { dst: var, src: v });
            }
            ExprKind::Index { obj, index } => {
                let list = self.expr(obj);
                if self.is_py(list) {
                    self.py_set_index(list, index, v);
                    return;
                }
                let i = self.expr(index);
                if self.is_tensor(list) {
                    self.lend(obj);
                    self.set_item(list, i, v, index.span);
                    return;
                }
                if matches!(self.local_ty(list), Type::Dict(..)) {
                    self.emit(Inst::MapSet {
                        map: list,
                        key: i,
                        value: v,
                    });
                    return;
                }
                self.emit(Inst::ListSet {
                    list,
                    index: i,
                    value: v,
                    loc: index.span,
                });
            }
            ExprKind::Attribute { obj, name, .. } => {
                let o = self.expr(obj);
                if self.is_py(o) {
                    self.py_set_attribute(o, name, v, target.span);
                    return;
                }
                let field = self.field_index(obj, name);
                self.emit(Inst::SetField {
                    obj: o,
                    field,
                    value: v,
                });
            }
            _ => {}
        }
    }

    /// `x[i] = v` for a tensor: the new tensor goes back to where `x` was read from.
    fn set_item(&mut self, x: LocalId, i: LocalId, v: LocalId, loc: Span) {
        let ty = erase(&self.local_ty(x));
        let v = match self.is_tensor(v) {
            true => v,
            false => self.tensor_op("scalar", ty.clone(), vec![v], vec![], loc),
        };
        let update = |dst| Inst::TensorUpdate {
            dst,
            op: "set",
            args: vec![i, v],
            axis: 0,
            loc,
        };
        if !self.locals[x as usize].is_temp {
            self.emit(update(x));
            return;
        }
        // A temporary is written once: by the read that `x` came from.
        let read = self
            .blocks
            .iter()
            .flat_map(|(insts, _)| insts)
            .find(|i| crate::validate::def(i) == Some(x))
            .cloned();
        let value = self.temp(ty.clone());
        self.emit(Inst::Copy { dst: value, src: x });
        // Take it out of there meanwhile: only a tensor that nobody else holds is changed in place.
        let none = self.tensor_op("taken", ty, vec![], vec![], loc);
        match &read {
            Some(Inst::GetField { obj, field, .. }) => {
                self.emit(Inst::SetField {
                    obj: *obj,
                    field: *field,
                    value: none,
                });
            }
            Some(Inst::ListGet {
                list, index, loc, ..
            }) => self.emit(Inst::ListSet {
                list: *list,
                index: *index,
                value: none,
                loc: *loc,
            }),
            _ => {}
        }
        self.emit(update(value));
        match read {
            Some(Inst::GetField { obj, field, .. }) => {
                self.emit(Inst::SetField { obj, field, value });
            }
            Some(Inst::ListGet {
                list, index, loc, ..
            }) => self.emit(Inst::ListSet {
                list,
                index,
                value,
                loc,
            }),
            Some(Inst::MapGet { map, key, .. }) => self.emit(Inst::MapSet { map, key, value }),
            Some(Inst::Tensor {
                op: "select", args, ..
            }) => self.set_item(args[0], args[1], value, loc),
            _ => {} // the result of a call: nobody can see the change
        }
    }

    fn field_index(&self, obj: &Expr, name: &str) -> usize {
        let Type::Struct(sname) = self.sh.checked.ty(obj) else {
            return 0;
        };
        let record = self.sh.checked.records.iter().find(|(n, _)| n == sname);
        let fields = match self.sh.checked.struct_info(sname) {
            Some(info) => Some(&info.fields),
            None => record.map(|(_, fields)| fields),
        };
        fields
            .and_then(|f| f.iter().position(|(n, _)| n == name))
            .unwrap_or(0)
    }

    fn aug_assign(&mut self, span: Span, op: BinOp, target: &'a Expr, value: &'a Expr) {
        let v = self.expr(value); // the value first
        let ty = self.ty(target);
        // `xs[i] += v` with a list of objects is a list first.
        let holder = match &target.kind {
            ExprKind::Index { obj, .. } | ExprKind::Attribute { obj, .. } => self.ty(obj),
            _ => ty.clone(),
        };
        if holder == Type::Prim(scepter_sema::Prim::Py) {
            self.py_update(span, op, target, v);
            return;
        }
        match &target.kind {
            ExprKind::Name(_) => {
                let cur = self.expr(target);
                self.lend(target);
                if self.is_tensor(cur) {
                    let src = self.tensor_binary(op, cur, v, erase(&ty), span);
                    self.emit(Inst::Copy { dst: cur, src });
                    return;
                }
                self.emit(Inst::Binary {
                    dst: cur,
                    op,
                    lhs: cur,
                    rhs: v,
                    loc: span,
                });
            }
            ExprKind::Index { obj, index } if matches!(self.ty(obj), Type::Tensor { .. }) => {
                let x = self.expr(obj);
                let i = self.expr(index);
                let cur = self.tensor_op("select", ty.clone(), vec![x, i], vec![0], index.span);
                let r = self.tensor_binary(op, cur, v, ty, span);
                self.lend(obj);
                self.set_item(x, i, r, index.span);
            }
            ExprKind::Index { obj, index } if matches!(self.ty(obj), Type::Dict(..)) => {
                let map = self.expr(obj);
                let key = self.expr(index);
                let cur = self.temp(ty.clone());
                self.emit(Inst::MapGet {
                    dst: cur,
                    map,
                    key,
                    loc: index.span,
                });
                let r = self.combine(op, cur, v, ty, span);
                self.emit(Inst::MapSet { map, key, value: r });
            }
            ExprKind::Index { obj, index } => {
                let list = self.expr(obj);
                let i = self.expr(index);
                let cur = self.temp(ty.clone());
                self.emit(Inst::ListGet {
                    dst: cur,
                    list,
                    index: i,
                    loc: index.span,
                });
                let r = self.combine(op, cur, v, ty, span);
                self.emit(Inst::ListSet {
                    list,
                    index: i,
                    value: r,
                    loc: index.span,
                });
            }
            ExprKind::Attribute { obj, name, .. } => {
                let o = self.expr(obj);
                let field = self.field_index(obj, name);
                let cur = self.temp(ty.clone());
                self.emit(Inst::GetField {
                    dst: cur,
                    obj: o,
                    field,
                });
                let r = self.combine(op, cur, v, ty, span);
                self.emit(Inst::SetField {
                    obj: o,
                    field,
                    value: r,
                });
            }
            _ => {}
        }
    }

    /// `cur op v` for an augmented assignment to an item or a field.
    fn combine(&mut self, op: BinOp, cur: LocalId, v: LocalId, ty: Type, loc: Span) -> LocalId {
        if matches!(ty, Type::Tensor { .. }) {
            return self.tensor_binary(op, cur, v, ty, loc);
        }
        if self.is_py(cur) {
            return self.py_binary(op, cur, v, loc);
        }
        let dst = self.temp(ty);
        self.emit(Inst::Binary {
            dst,
            op,
            lhs: cur,
            rhs: v,
            loc,
        });
        dst
    }

    fn if_stmt(&mut self, cond: &'a Expr, body: &'a [Stmt], orelse: &'a [Stmt]) {
        let c = self.cond(cond);
        let then_b = self.new_block();
        let else_b = self.new_block();
        let join = self.new_block();
        self.branch(c, then_b, else_b);
        self.cur = then_b;
        self.block(body);
        self.jump_to(join, else_b);
        self.block(orelse);
        self.jump_to(join, join);
    }

    fn while_stmt(&mut self, cond: &'a Expr, body: &'a [Stmt]) {
        let header = self.new_block();
        let body_b = self.new_block();
        let exit = self.new_block();
        self.jump_to(header, header);
        let c = self.cond(cond);
        self.branch(c, body_b, exit);
        self.cur = body_b;
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: header,
            withs: self.withs.len(),
            tries: self.tries.handlers.len(),
        });
        self.block(body);
        self.loops.pop();
        self.jump_to(header, exit);
    }

    fn for_stmt(&mut self, var: &'a str, iterable: &'a Expr, body: &'a [Stmt]) {
        if self.sh.checked.calls.get(&iterable.id) == Some(&CallKind::Range) {
            self.for_range(var, iterable, body);
        } else {
            self.for_list(var, iterable, body);
        }
    }

    fn for_range(&mut self, var: &'a str, iterable: &'a Expr, body: &'a [Stmt]) {
        let ExprKind::Call { args, .. } = &iterable.kind else {
            return;
        };
        let raw: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
        let ty = self.local_ty(raw[0]);
        // The bounds are read once, when the loop starts: copy them, so that assigning to a
        // variable that was used as a bound does not change the loop that is already running.
        let vals: Vec<LocalId> = raw
            .iter()
            .map(|r| {
                let t = self.temp(ty.clone());
                self.emit(Inst::Copy { dst: t, src: *r });
                t
            })
            .collect();
        let (start, stop, step) = match vals.len() {
            1 => {
                let zero = self.konst(ty.clone(), Const::Int(0));
                let one = self.konst(ty.clone(), Const::Int(1));
                (zero, vals[0], one)
            }
            2 => {
                let one = self.konst(ty.clone(), Const::Int(1));
                (vals[0], vals[1], one)
            }
            _ => (vals[0], vals[1], vals[2]),
        };
        if vals.len() == 3 {
            // A zero step is an error (E0505), found when the loop starts.
            let zero = self.konst(ty.clone(), Const::Int(0));
            let is_zero = self.temp(Self::bool_ty());
            self.emit(Inst::Binary {
                dst: is_zero,
                op: BinOp::Eq,
                lhs: step,
                rhs: zero,
                loc: args[2].value.span,
            });
            let trap_b = self.new_block();
            let go = self.new_block();
            self.branch(is_zero, trap_b, go);
            self.cur = trap_b;
            self.terminate(Term::Trap {
                code: "E0505",
                title: "range step cannot be zero".to_string(),
                label: String::new(),
                loc: args[2].value.span,
            });
            self.cur = go;
        }
        self.range_loop(var, ty, start, stop, step, body);
    }

    /// `for var in range(start, stop, step): body` with the bounds already in locals.
    fn range_loop(
        &mut self,
        var: &'a str,
        ty: Type,
        start: LocalId,
        stop: LocalId,
        step: LocalId,
        body: &'a [Stmt],
    ) {
        let cur = self.temp(ty.clone());
        self.emit(Inst::Copy {
            dst: cur,
            src: start,
        });
        let header = self.new_block();
        let body_b = self.new_block();
        let latch = self.new_block();
        let exit = self.new_block();
        self.jump_to(header, header);
        let go = self.temp(Self::bool_ty());
        self.emit(Inst::RangeContinues {
            dst: go,
            cur,
            stop,
            step,
        });
        self.branch(go, body_b, exit);
        self.cur = body_b;
        self.scopes.push(HashMap::new());
        let v = self.var(var, ty);
        self.emit(Inst::Copy { dst: v, src: cur });
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: latch,
            withs: self.withs.len(),
            tries: self.tries.handlers.len(),
        });
        self.stmts(body);
        self.loops.pop();
        self.scopes.pop();
        self.jump_to(latch, latch);
        self.emit(Inst::RangeAdvance {
            dst: cur,
            cur,
            stop,
            step,
        });
        self.jump_to(header, exit);
    }

    /// `par for var in range(...)`: the body becomes a function `__par<k>(lo, hi, captured...)`
    /// that runs iterations lo..hi, and the loop a call to it, which the back ends run on the
    /// thread pool. Returns false (lower it as a plain loop) for a `par for` inside another one
    /// (the runtime would run it on the same thread anyway), over a list, with a step, or over
    /// u64 (the pool counts in i64).
    fn par_for(&mut self, var: &'a str, iterable: &'a Expr, body: &'a [Stmt]) -> bool {
        let ExprKind::Call { args, .. } = &iterable.kind else {
            return false;
        };
        let ty = self.ty(&args[0].value);
        let fits_i64 = ty.prim().is_some_and(|p| {
            p.is_int() && p.name() != "u64" && p.name() != "i128" && p.name() != "u128"
        });
        if self.outer.is_some()
            || self.sh.checked.calls.get(&iterable.id) != Some(&CallKind::Range)
            || args.len() > 2
            || !fits_i64
        {
            return false;
        }
        let raw: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
        let (start, stop) = if raw.len() == 1 {
            (self.konst(ty.clone(), Const::Int(0)), raw[0])
        } else {
            (raw[0], raw[1])
        };
        let mut c = FnLower::new(self.sh);
        let types = self.locals.iter().map(|l| l.ty.clone()).collect();
        c.outer = Some((self.scopes.clone(), types));
        let lo = c.temp(ty.clone());
        let hi = c.temp(ty.clone());
        let one = c.konst(ty.clone(), Const::Int(1));
        c.range_loop(var, ty.clone(), lo, hi, one, body);
        let none = Type::Prim(scepter_sema::Prim::None);
        c.finish_function(&none);
        let mut params = vec![lo, hi];
        let mut call_args = vec![start, stop];
        for (outer_id, param) in &c.captures {
            params.push(*param);
            call_args.push(*outer_id);
        }
        // The checker knows names, not objects: when a list the body writes and another captured list
        // of its type are the same object, the loop runs on this thread, in order.
        let written: Vec<LocalId> = c
            .blocks
            .iter()
            .flat_map(|(insts, _)| insts)
            .filter_map(|i| match i {
                Inst::ListSet { list, .. } => Some(*list),
                _ => None,
            })
            .collect();
        let buffer = |list: LocalId| Buffer {
            list,
            row: None,
            elem: Type::Error, // not needed to compare the objects
            written: false,
        };
        let mut distinct = Vec::new();
        for (k, (a, pa)) in c.captures.iter().enumerate() {
            for (b, pb) in &c.captures[k + 1..] {
                if (written.contains(pa) || written.contains(pb))
                    && self.locals[*a as usize].ty == self.locals[*b as usize].ty
                {
                    distinct.push((buffer(*a), buffer(*b)));
                }
            }
        }
        let after = if distinct.is_empty() {
            None
        } else {
            let zero = self.konst(Self::i64_ty(), Const::Int(0));
            let one = self.konst(Self::i64_ty(), Const::Int(1));
            let ok = self.temp(Self::bool_ty());
            self.emit(Inst::LoopGuard {
                dst: ok,
                cur: zero,
                stop: one,
                accesses: vec![],
                distinct,
            });
            let (pool, plain, after) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(ok, pool, plain);
            self.cur = plain;
            let one = self.konst(ty.clone(), Const::Int(1));
            self.range_loop(var, ty, start, stop, one, body);
            self.jump_to(after, pool);
            self.cur = pool;
            Some(after)
        };
        let mut bodies = self.sh.extra.borrow_mut();
        let name = format!("__par{}", bodies.len());
        bodies.push(c.into_func(&name, params, none, iterable.span));
        let id = (self.sh.func_ids.len() + bodies.len() - 1) as FuncId;
        drop(bodies);
        self.emit(Inst::Call {
            dst: None,
            func: id,
            args: call_args,
            loc: iterable.span,
        });
        if let Some(after) = after {
            self.jump_to(after, after);
        }
        true
    }

    fn for_list(&mut self, var: &'a str, iterable: &'a Expr, body: &'a [Stmt]) {
        let list = self.expr(iterable);
        if self.is_py(list) {
            self.for_object(var, list, body, iterable.span);
            return;
        }
        let list_ty = self.local_ty(list);
        let (elem_ty, snap) = match &list_ty {
            // A dict or set is walked through a fresh list of its keys (also a snapshot).
            Type::Dict(k, _) | Type::Set(k) => {
                let snap = self.temp(Type::list((**k).clone()));
                let method = if matches!(list_ty, Type::Dict(..)) {
                    "keys"
                } else {
                    "items"
                };
                self.emit(Inst::MapMethod {
                    dst: snap,
                    method: method.to_string(),
                    map: list,
                    args: vec![],
                });
                ((**k).clone(), snap)
            }
            _ => {
                let elem_ty = match &list_ty {
                    Type::List(e) => (**e).clone(),
                    _ => Type::Error,
                };
                let snap = self.temp(list_ty.clone());
                self.emit(Inst::ListCopy { dst: snap, list });
                (elem_ty, snap)
            }
        };
        let n = self.temp(Self::i64_ty());
        let no_loc = Span::default();
        self.emit(Inst::Builtin {
            dst: Some(n),
            which: Builtin::Len,
            args: vec![snap],
            loc: no_loc,
        });
        let i = self.konst(Self::i64_ty(), Const::Int(0));
        let one = self.konst(Self::i64_ty(), Const::Int(1));
        let header = self.new_block();
        let body_b = self.new_block();
        let latch = self.new_block();
        let exit = self.new_block();
        self.jump_to(header, header);
        let go = self.temp(Self::bool_ty());
        self.emit(Inst::Binary {
            dst: go,
            op: BinOp::Lt,
            lhs: i,
            rhs: n,
            loc: no_loc,
        });
        self.branch(go, body_b, exit);
        self.cur = body_b;
        self.scopes.push(HashMap::new());
        let v = self.var(var, erase(&elem_ty));
        self.emit(Inst::ListGetUnchecked {
            dst: v,
            list: snap,
            index: i,
            buffer: None,
        });
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: latch,
            withs: self.withs.len(),
            tries: self.tries.handlers.len(),
        });
        self.stmts(body);
        self.loops.pop();
        self.scopes.pop();
        self.jump_to(latch, latch);
        self.emit(Inst::Binary {
            dst: i,
            op: BinOp::Add,
            lhs: i,
            rhs: one,
            loc: no_loc,
        });
        self.jump_to(header, exit);
    }

    // ---- match ----

    fn match_stmt(&mut self, stmt: &'a Stmt, subject: &'a Expr, cases: &'a [Case]) {
        let s = self.expr(subject);
        let sty = self.ty(subject);
        let variants = self.sh.checked.variants_of(&sty);
        let variant_index = |name: &str| {
            variants
                .as_ref()
                .and_then(|vs| vs.iter().position(|(v, _)| v == name))
        };

        // What each case tests: nothing, a variant (by number), or a literal.
        enum Test<'e> {
            Always,
            Variant(usize),
            Literal(&'e Expr),
        }
        let tests: Vec<Test<'a>> = cases
            .iter()
            .map(|c| match &c.pattern.kind {
                PatternKind::Wildcard => Test::Always,
                PatternKind::Name(n) => variant_index(n).map_or(Test::Always, Test::Variant),
                PatternKind::Literal(e) => Test::Literal(e),
                PatternKind::Variant { variant, .. } => {
                    variant_index(variant).map_or(Test::Always, Test::Variant)
                }
            })
            .collect();

        let join = self.new_block();
        let bodies: Vec<BlockId> = cases.iter().map(|_| self.new_block()).collect();
        let no_match = self.new_block();

        if let Some(vs) = &variants
            && !tests.iter().any(|t| matches!(t, Test::Literal(_)))
        {
            // An enum, Option or Result: one switch on the tag.
            let tag = self.temp(Self::i64_ty());
            self.emit(Inst::EnumTag { dst: tag, src: s });
            let mut table = Vec::new();
            for v in 0..vs.len() {
                let target = tests
                    .iter()
                    .position(|t| {
                        matches!(t, Test::Always) || matches!(t, Test::Variant(x) if *x == v)
                    })
                    .map_or(no_match, |i| bodies[i]);
                table.push((v as i64, target));
            }
            self.terminate_keep(Term::Switch {
                value: tag,
                cases: table,
                default: no_match,
            });
        } else {
            // Numbers, strings, bools: test the cases one after the other.
            for (i, test) in tests.iter().enumerate() {
                let next = if i + 1 < tests.len() {
                    self.new_block()
                } else {
                    no_match
                };
                match test {
                    Test::Always => self.terminate_keep(Term::Jump(bodies[i])),
                    Test::Variant(v) => {
                        // not reached for enums (handled by the switch above)
                        let tag = self.temp(Self::i64_ty());
                        self.emit(Inst::EnumTag { dst: tag, src: s });
                        let want = self.konst(Self::i64_ty(), Const::Int(*v as i128));
                        let hit = self.temp(Self::bool_ty());
                        self.emit(Inst::Binary {
                            dst: hit,
                            op: BinOp::Eq,
                            lhs: tag,
                            rhs: want,
                            loc: Span::default(),
                        });
                        self.branch(hit, bodies[i], next);
                    }
                    Test::Literal(e) => {
                        let lit = self.expr(e);
                        let hit = self.temp(Self::bool_ty());
                        self.emit(Inst::Binary {
                            dst: hit,
                            op: BinOp::Eq,
                            lhs: lit,
                            rhs: s,
                            loc: Span::default(),
                        });
                        self.branch(hit, bodies[i], next);
                    }
                }
                self.cur = next;
            }
            if tests.is_empty() {
                self.terminate_keep(Term::Jump(no_match));
            }
        }

        // `no match` can only be reached when the checker's exhaustiveness check was bypassed.
        self.cur = no_match;
        self.terminate_keep(Term::Trap {
            code: "E0405",
            title: "no case matched".to_string(),
            label: "the match is not exhaustive".to_string(),
            loc: stmt.span,
        });

        for (i, case) in cases.iter().enumerate() {
            self.cur = bodies[i];
            self.scopes.push(HashMap::new());
            self.bind_pattern(&case.pattern.kind, s, &sty, variants.as_deref());
            self.stmts(&case.body);
            self.scopes.pop();
            self.jump_to(join, join);
        }
        self.cur = join;
    }

    /// Terminate the current block without starting a new one (the caller sets `cur` itself).
    fn terminate_keep(&mut self, term: Term) {
        let slot = &mut self.blocks[self.cur as usize].1;
        if slot.is_none() {
            *slot = Some(term);
        }
    }

    /// Declare what a pattern binds, assuming it matched `s`.
    fn bind_pattern(
        &mut self,
        pat: &'a PatternKind,
        s: LocalId,
        sty: &Type,
        variants: Option<&[(String, Vec<Type>)]>,
    ) {
        match pat {
            PatternKind::Name(n) => {
                let is_variant = variants.is_some_and(|vs| vs.iter().any(|(v, _)| v == n));
                if !is_variant {
                    let v = self.var(n, sty.clone());
                    self.emit(Inst::Copy { dst: v, src: s });
                }
            }
            PatternKind::Variant {
                variant, bindings, ..
            } => {
                let Some(vs) = variants else { return };
                let Some((vi, (_, payload))) =
                    vs.iter().enumerate().find(|(_, (v, _))| v == variant)
                else {
                    return;
                };
                for (i, name) in bindings.iter().enumerate() {
                    if let Some(name) = name {
                        let v = self.var(name, payload[i].clone());
                        self.emit(Inst::EnumPayload {
                            dst: v,
                            src: s,
                            variant: vi,
                            index: i,
                        });
                    }
                }
            }
            PatternKind::Wildcard | PatternKind::Literal(_) => {}
        }
    }

    // ---- expressions ----

    fn expr(&mut self, e: &'a Expr) -> LocalId {
        if self.sh.checked.objects.contains(&e.id) {
            return self.py_arg(e);
        }
        self.as_it_is(e)
    }

    /// The value of an expression, before it becomes an object of Python.
    fn as_it_is(&mut self, e: &'a Expr) -> LocalId {
        let v = self.value(e);
        if let Some(dims) = self.sh.checked.shape_checks.get(&e.id) {
            self.check_shape(v, dims, e.span);
        }
        v
    }

    fn value(&mut self, e: &'a Expr) -> LocalId {
        match &e.kind {
            ExprKind::Int { value, .. } => {
                let ty = self.ty(e);
                let c = int_or_float(*value as i128, &ty);
                self.konst(ty, c)
            }
            ExprKind::Float { value, .. } => {
                let ty = self.ty(e);
                self.konst(ty, Const::Float(*value))
            }
            ExprKind::Str(s) => self.konst(self.ty(e), Const::Str(s.clone())),
            ExprKind::Bool(b) => self.konst(self.ty(e), Const::Bool(*b)),
            ExprKind::None => self.konst(self.ty(e), Const::None),
            ExprKind::Name(name) => self.name(e, name),
            ExprKind::List(_) if self.ty(e) == Type::Prim(scepter_sema::Prim::Py) => self.py_arg(e),
            ExprKind::List(items) => {
                let elems: Vec<LocalId> = items.iter().map(|i| self.expr(i)).collect();
                let dst = self.temp(self.ty(e));
                self.emit(Inst::NewList { dst, elems });
                dst
            }
            ExprKind::Unary { op, operand } => self.unary(e, *op, operand),
            ExprKind::Binary { op, left, right } => self.binary(e, *op, left, right),
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => self.ternary(e, cond, then, otherwise),
            ExprKind::Call { func, args } => self.call(e, func, args),
            ExprKind::Index { obj, index } if matches!(self.ty(obj), Type::Dict(..)) => {
                let map = self.expr(obj);
                let key = self.expr(index);
                let dst = self.temp(self.ty(e));
                self.emit(Inst::MapGet {
                    dst,
                    map,
                    key,
                    loc: index.span,
                });
                dst
            }
            // The checker lets these stand only where Python gets them (`py_arg`).
            ExprKind::Tuple(_) | ExprKind::Slice(_) => self.temp(self.ty(e)),
            ExprKind::Index { obj, index } => {
                let list = self.expr(obj);
                if self.is_py(list) {
                    return self.py_index(list, index);
                }
                let i = self.expr(index);
                if self.is_tensor(list) {
                    let ty = self.ty(e);
                    return self.tensor_op("select", ty, vec![list, i], vec![0], index.span);
                }
                if matches!(self.local_ty(list), Type::Vec(..)) {
                    return self.vec_op("item", self.ty(e), vec![list, i], index.span);
                }
                let dst = self.temp(self.ty(e));
                self.emit(Inst::ListGet {
                    dst,
                    list,
                    index: i,
                    loc: index.span,
                });
                dst
            }
            ExprKind::Attribute { obj, name, .. } => self.attribute(e, obj, name),
        }
    }

    fn name(&mut self, e: &'a Expr, name: &str) -> LocalId {
        match self.sh.checked.names.get(&e.id) {
            Some(NameKind::Const) => {
                let dst = self.temp(self.ty(e));
                let id = self.sh.global_ids[name];
                self.emit(Inst::LoadGlobal { dst, id });
                dst
            }
            Some(NameKind::Top) => {
                let dst = self.temp(self.ty(e));
                let id = self.sh.top_ids[name];
                self.emit(Inst::LoadGlobal { dst, id });
                dst
            }
            Some(NameKind::Nothing) => {
                let dst = self.temp(self.ty(e));
                self.emit(Inst::NewEnum {
                    dst,
                    variant: 1,
                    payload: vec![],
                });
                dst
            }
            Some(NameKind::Func) => {
                let dst = self.temp(self.ty(e));
                let func = self.sh.func_ids.get(name).copied().unwrap_or(0);
                self.emit(Inst::FuncValue { dst, func });
                dst
            }
            _ => self.lookup(name).unwrap_or_else(|| self.temp(self.ty(e))),
        }
    }

    fn unary(&mut self, e: &'a Expr, op: UnOp, operand: &'a Expr) -> LocalId {
        let ty = self.ty(e);
        if op == UnOp::Neg {
            // `-128i8`: the literal 128 does not fit an i8, so negate it at compile time.
            match &operand.kind {
                ExprKind::Int { value, .. } => {
                    let c = int_or_float(-(*value as i128), &ty);
                    return self.konst(ty, c);
                }
                ExprKind::Float { value, .. } => return self.konst(ty, Const::Float(-*value)),
                _ => {}
            }
        }
        let mut src = self.expr(operand);
        if self.is_tensor(src) {
            return self.tensor_op("neg", ty, vec![src], vec![], e.span);
        }
        if self.is_py(src) {
            match op {
                UnOp::Neg => return self.py("neg", ty, vec![src], e.span),
                UnOp::Not => src = self.py("truth", ty.clone(), vec![src], operand.span),
                _ => return self.py("invert", ty, vec![src], e.span),
            }
        }
        let dst = self.temp(ty);
        self.emit(Inst::Unary {
            dst,
            op,
            src,
            loc: e.span,
        });
        dst
    }

    fn binary(&mut self, e: &'a Expr, op: BinOp, left: &'a Expr, right: &'a Expr) -> LocalId {
        let ty = self.ty(e);
        if matches!(op, BinOp::And | BinOp::Or) {
            // `a and b`: evaluate b only when a is true. `a or b`: only when a is false.
            let res = self.temp(Self::bool_ty());
            let l = self.cond(left);
            self.emit(Inst::Copy { dst: res, src: l });
            let rhs_b = self.new_block();
            let end = self.new_block();
            if op == BinOp::And {
                self.branch(l, rhs_b, end);
            } else {
                self.branch(l, end, rhs_b);
            }
            self.cur = rhs_b;
            let r = self.cond(right);
            self.emit(Inst::Copy { dst: res, src: r });
            self.jump_to(end, end);
            return res;
        }
        let l = self.expr(left);
        let r = self.expr(right);
        if self.is_py(l) || self.is_py(r) {
            return self.py_binary(op, l, r, e.span);
        }
        // A comparison of vectors gives a mask, so what a number fills comes from the operands.
        let mut lanes = ty.clone();
        for x in [l, r] {
            if matches!(self.local_ty(x), Type::Vec(..)) {
                lanes = self.local_ty(x);
            }
        }
        let (l, r) = (self.lanes(l, &lanes), self.lanes(r, &lanes));
        if self.is_tensor(l) || self.is_tensor(r) {
            return self.tensor_binary(op, l, r, ty, e.span);
        }
        let dst = self.temp(ty);
        self.emit(Inst::Binary {
            dst,
            op,
            lhs: l,
            rhs: r,
            loc: e.span,
        });
        dst
    }

    /// `x` as an operand of an operation on vectors of type `ty`: a number fills every lane.
    fn lanes(&mut self, x: LocalId, ty: &Type) -> LocalId {
        if !matches!(ty, Type::Vec(..)) || self.local_ty(x) == *ty {
            return x;
        }
        self.vec_op("fill", ty.clone(), vec![x], Span::default())
    }

    fn vec_op(&mut self, op: &'static str, ty: Type, args: Vec<LocalId>, loc: Span) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Vec {
            dst: Some(dst),
            op,
            args,
            loc,
        });
        dst
    }

    fn ternary(
        &mut self,
        e: &'a Expr,
        cond: &'a Expr,
        then: &'a Expr,
        otherwise: &'a Expr,
    ) -> LocalId {
        let res = self.temp(self.ty(e));
        let c = self.cond(cond);
        let then_b = self.new_block();
        let else_b = self.new_block();
        let join = self.new_block();
        self.branch(c, then_b, else_b);
        self.cur = then_b;
        let a = self.expr(then);
        self.emit(Inst::Copy { dst: res, src: a });
        self.jump_to(join, else_b);
        let b = self.expr(otherwise);
        self.emit(Inst::Copy { dst: res, src: b });
        self.jump_to(join, join);
        res
    }

    fn attribute(&mut self, e: &'a Expr, obj: &'a Expr, name: &str) -> LocalId {
        match self.sh.checked.attrs.get(&e.id) {
            Some(AttrKind::Variant { variant, .. }) => {
                let dst = self.temp(self.ty(e));
                let idx = self.variant_number(&self.ty(e), variant);
                self.emit(Inst::NewEnum {
                    dst,
                    variant: idx,
                    payload: vec![],
                });
                dst
            }
            _ => {
                let o = self.expr(obj);
                if self.is_py(o) {
                    return self.py_attribute(o, name, e.span);
                }
                let field = self.field_index(obj, name);
                let dst = self.temp(self.ty(e));
                self.emit(Inst::GetField { dst, obj: o, field });
                dst
            }
        }
    }

    fn variant_number(&self, ty: &Type, variant: &str) -> usize {
        self.sh
            .checked
            .variants_of(ty)
            .and_then(|vs| vs.iter().position(|(v, _)| v == variant))
            .unwrap_or(0)
    }

    // ---- calls ----

    fn call(&mut self, e: &'a Expr, func: &'a Expr, args: &'a [Arg]) -> LocalId {
        let kind = self.sh.checked.calls.get(&e.id).cloned();
        let ty = self.ty(e);
        match kind {
            Some(CallKind::Func(name)) => {
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                let id = self.sh.func_ids.get(&name).copied().unwrap_or(0);
                let dst = self.temp(ty);
                self.emit(Inst::Call {
                    dst: Some(dst),
                    func: id,
                    args: vals,
                    loc: e.span,
                });
                dst
            }
            Some(CallKind::Method {
                struct_name,
                method,
            }) => {
                let ExprKind::Attribute { obj, .. } = &func.kind else {
                    return self.temp(ty);
                };
                let recv = self.expr(obj);
                let mut vals = vec![recv];
                vals.extend(args.iter().map(|a| self.expr(&a.value)));
                let id = self
                    .sh
                    .func_ids
                    .get(&format!("{struct_name}::{method}"))
                    .copied()
                    .unwrap_or(0);
                let dst = self.temp(ty);
                self.emit(Inst::Call {
                    dst: Some(dst),
                    func: id,
                    args: vals,
                    loc: e.span,
                });
                dst
            }
            Some(CallKind::Construct(name)) => self.construct(e, &name, args),
            Some(CallKind::Variant { variant, .. }) => {
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                let idx = self.variant_number(&ty, &variant);
                let dst = self.temp(ty);
                self.emit(Inst::NewEnum {
                    dst,
                    variant: idx,
                    payload: vals,
                });
                dst
            }
            Some(CallKind::Append) => {
                let ExprKind::Attribute { obj, .. } = &func.kind else {
                    return self.temp(ty);
                };
                let list = self.expr(obj);
                let value = self.expr(&args[0].value);
                self.emit(Inst::ListAppend { list, value });
                self.konst(ty, Const::None)
            }
            Some(CallKind::MapMethod(method)) => {
                let ExprKind::Attribute { obj, .. } = &func.kind else {
                    return self.temp(ty);
                };
                let map = self.expr(obj);
                if matches!(self.local_ty(map), Type::Vec(..)) {
                    let op = match method.as_str() {
                        "max" => "max",
                        "min" => "min",
                        _ => "sum",
                    };
                    return self.vec_op(op, ty, vec![map], e.span);
                }
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                let dst = self.temp(ty);
                self.emit(Inst::MapMethod {
                    dst,
                    method,
                    map,
                    args: vals,
                });
                dst
            }
            Some(CallKind::ListMethod(method)) => {
                let ExprKind::Attribute { obj, .. } = &func.kind else {
                    return self.temp(ty);
                };
                let list = self.expr(obj);
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                let dst = self.temp(ty);
                if method == "copy" {
                    self.emit(Inst::ListCopy { dst, list });
                } else {
                    self.emit(Inst::ListMethod {
                        dst,
                        method,
                        list,
                        args: vals,
                        loc: e.span,
                    });
                }
                dst
            }
            Some(CallKind::Builtin(name)) => self.builtin(e, &name, args),
            Some(CallKind::Python(op)) => self.python(e, func, args, op),
            Some(CallKind::Intrinsic(name)) => {
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                if name == "__py_import" {
                    return self.py("import", ty, vals, e.span);
                }
                let dst = self.temp(ty);
                self.emit(Inst::Intrinsic {
                    dst,
                    name,
                    args: vals,
                });
                dst
            }
            Some(CallKind::Tensor {
                op,
                args: which,
                ints,
                method,
            }) => self.tensor_call(e, func, args, (op, which, ints, method)),
            Some(CallKind::Model { op, step }) => self.model_call(e, op, &step, args),
            Some(CallKind::Grad { func, wrt, record }) => {
                self.grad_call(e, args, &func, wrt, record)
            }
            None if matches!(ty, Type::Grad { .. }) => {
                // `g = grad(f)`: only its type matters, a call of `g` names the function.
                let dst = self.temp(ty);
                self.emit(Inst::FuncValue { dst, func: 0 });
                dst
            }
            Some(CallKind::Range | CallKind::Value) | None => self.temp(ty),
        }
    }

    fn construct(&mut self, e: &'a Expr, name: &str, args: &'a [Arg]) -> LocalId {
        let checked = self.sh.checked;
        let info = checked
            .struct_info(name)
            .expect("struct exists after checking");
        let mut given: Vec<Option<LocalId>> = vec![None; info.fields.len()];
        for (i, a) in args.iter().enumerate() {
            let v = self.expr(&a.value);
            let slot = match &a.name {
                None => i,
                Some(n) => info.fields.iter().position(|(f, _)| f == n).unwrap_or(0),
            };
            given[slot] = Some(v);
        }
        // Fields without a value get their default, evaluated now (after all the arguments).
        let ast = self.sh.struct_asts.get(name).copied();
        let mut fields = Vec::new();
        for (i, (fname, _)) in info.fields.iter().enumerate() {
            let v = match given[i] {
                Some(v) => v,
                None => {
                    let default = ast
                        .and_then(|s| s.fields.iter().find(|f| &f.name == fname))
                        .and_then(|f| f.default.as_ref());
                    match default {
                        Some(d) => self.expr(d),
                        None => self.temp(info.fields[i].1.clone()),
                    }
                }
            };
            fields.push(v);
        }
        let dst = self.temp(self.ty(e));
        self.emit(Inst::NewStruct {
            dst,
            fields,
            on_stack: false,
        });
        dst
    }

    fn builtin(&mut self, e: &'a Expr, name: &str, args: &'a [Arg]) -> LocalId {
        let ty = self.ty(e);
        if name == "dict" || name == "set" {
            let dst = self.temp(ty);
            self.emit(Inst::NewMap { dst });
            return dst;
        }
        let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
        if let [v] = vals[..]
            && self.is_py(v)
            && !matches!(name, "print" | "Some" | "Ok" | "Err")
        {
            if name == "len" {
                return self.py("len", ty, vals, e.span);
            }
            return self.convert_object(v, &ty, e.span);
        }
        let simple = |which| (which, vals.clone());
        let (which, vals) = match name {
            "vec_load" => return self.vec_op("load", ty, vals, e.span),
            "vec_fill" => return self.vec_op("fill", ty, vals, e.span),
            "fma" | "select" => {
                return self.vec_op(
                    if name == "fma" { "fma" } else { "select" },
                    ty,
                    vals,
                    e.span,
                );
            }
            "vec_store" => {
                self.emit(Inst::Vec {
                    dst: None,
                    op: "store",
                    args: vals,
                    loc: e.span,
                });
                return self.konst(ty, Const::None);
            }
            "print" => (Builtin::Print, self.shown_first(vals, e.span)),
            "str" => simple(Builtin::Str),
            "len" => simple(Builtin::Len),
            "abs" => simple(Builtin::Abs),
            "min" => simple(Builtin::Min),
            "max" => simple(Builtin::Max),
            "sqrt" => simple(Builtin::Sqrt),
            "Some" | "Ok" | "Err" => {
                let dst = self.temp(ty.clone());
                let variant = self.variant_number(&ty, name);
                self.emit(Inst::NewEnum {
                    dst,
                    variant,
                    payload: vals,
                });
                return dst;
            }
            _ => {
                // i8(x) ... f64(x), int(x), float(x)
                let dst = self.temp(ty);
                self.emit(Inst::Convert {
                    dst,
                    src: vals[0],
                    name: name.to_string(),
                    loc: e.span,
                });
                return dst;
            }
        };
        let dst = self.temp(ty);
        // `sqrt` of a negative number points at its argument; the other errors at the whole call.
        let loc = match (which, args.first()) {
            (Builtin::Sqrt, Some(a)) => a.value.span,
            _ => e.span,
        };
        self.emit(Inst::Builtin {
            dst: Some(dst),
            which,
            args: vals,
            loc,
        });
        dst
    }
}
