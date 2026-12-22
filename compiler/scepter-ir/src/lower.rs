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

use crate::sir::{
    Block, BlockId, Builtin, Const, EnumDef, Func, FuncId, Global, Inst, Local, LocalId, Program,
    StructDef as SirStruct, Term,
};

/// Lower a checked module to SIR.
pub fn lower(module: &Module, checked: &Checked) -> Program {
    Lowering::new(module, checked).run()
}

/// Everything the function lowerings share (read-only).
struct Shared<'a> {
    checked: &'a Checked,
    /// "name" for functions, "Struct.method" for methods.
    func_ids: HashMap<String, FuncId>,
    global_ids: HashMap<String, u32>,
    struct_asts: HashMap<String, &'a StructDef>,
    /// Outlined `par for` bodies, numbered after the functions of `func_ids`.
    par_bodies: std::cell::RefCell<Vec<Func>>,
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
        Lowering {
            module,
            shared: Shared {
                checked,
                func_ids,
                global_ids,
                struct_asts,
                par_bodies: std::cell::RefCell::new(Vec::new()),
            },
        }
    }

    fn run(self) -> Program {
        let checked = self.shared.checked;
        let structs = checked
            .structs
            .iter()
            .map(|s| SirStruct {
                name: s.name.clone(),
                fields: s.fields.clone(),
            })
            .collect();
        let enums = checked
            .enums
            .iter()
            .map(|e| EnumDef {
                name: e.name.clone(),
                variants: e.variants.clone(),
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
                ty: checked.const_type(&c.name).cloned().unwrap_or(Type::Error),
                literal: literal_const(&c.value, checked),
            })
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
        let mut funcs: Vec<Func> = funcs.into_iter().flatten().collect();
        funcs.append(&mut self.shared.par_bodies.borrow_mut());

        // The start-up function: computes every constant that is not a plain literal.
        let needs_init = globals.iter().any(|g| g.literal.is_none());
        let init = if needs_init {
            let f = FnLower::lower_init(&self.shared, &const_asts);
            funcs.push(f);
            Some((funcs.len() - 1) as FuncId)
        } else {
            None
        };
        let main = self.shared.func_ids.get("main").copied().unwrap_or(0);
        Program {
            structs,
            enums,
            globals,
            funcs,
            init,
            main,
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
        for (p, ty) in src_params.iter().zip(param_types) {
            params.push(fl.var(&p.name, ty.clone()));
        }
        fl.stmts(&node.body);
        fl.finish_function(ret);
        fl.into_func(name, params, ret.clone(), node.span)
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
            blocks: self
                .blocks
                .into_iter()
                .map(|(insts, term)| Block {
                    insts,
                    term: term.unwrap_or(Term::Unreachable),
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
        let ty = types[outer_id as usize].clone();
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
        self.blocks[self.cur as usize].0.push(inst);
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

    fn ty(&self, e: &Expr) -> Type {
        self.sh.checked.ty(e).clone()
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
            StmtKind::Assign { target, value, .. } => self.assign(target, value),
            StmtKind::AugAssign { op, target, value } => {
                self.aug_assign(s.span, *op, target, value)
            }
            StmtKind::Pass => {}
            StmtKind::Break => {
                if let Some(l) = self.loops.last() {
                    let t = l.break_to;
                    self.terminate(Term::Jump(t));
                }
            }
            StmtKind::Continue => {
                if let Some(l) = self.loops.last() {
                    let t = l.continue_to;
                    self.terminate(Term::Jump(t));
                }
            }
            StmtKind::Return(value) => {
                let v = value.as_ref().map(|e| self.expr(e));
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
        }
    }

    fn assign(&mut self, target: &'a Expr, value: &'a Expr) {
        let v = self.expr(value); // the value first, like the prototype
        match &target.kind {
            ExprKind::Name(name) => {
                let ty = self.ty(target);
                let var = match self.lookup(name) {
                    Some(id) => id,
                    None => self.var(name, ty),
                };
                self.emit(Inst::Copy { dst: var, src: v });
            }
            ExprKind::Index { obj, index } => {
                let list = self.expr(obj);
                let i = self.expr(index);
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

    fn field_index(&self, obj: &Expr, name: &str) -> usize {
        if let Type::Struct(sname) = self.sh.checked.ty(obj)
            && let Some(info) = self.sh.checked.struct_info(sname)
        {
            return info.fields.iter().position(|(n, _)| n == name).unwrap_or(0);
        }
        0
    }

    fn aug_assign(&mut self, span: Span, op: BinOp, target: &'a Expr, value: &'a Expr) {
        let v = self.expr(value); // the value first
        let ty = self.ty(target);
        match &target.kind {
            ExprKind::Name(_) => {
                let cur = self.expr(target);
                self.emit(Inst::Binary {
                    dst: cur,
                    op,
                    lhs: cur,
                    rhs: v,
                    loc: span,
                });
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
                let r = self.temp(ty);
                self.emit(Inst::Binary {
                    dst: r,
                    op,
                    lhs: cur,
                    rhs: v,
                    loc: span,
                });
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
                let r = self.temp(ty);
                self.emit(Inst::Binary {
                    dst: r,
                    op,
                    lhs: cur,
                    rhs: v,
                    loc: span,
                });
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
                let r = self.temp(ty);
                self.emit(Inst::Binary {
                    dst: r,
                    op,
                    lhs: cur,
                    rhs: v,
                    loc: span,
                });
                self.emit(Inst::SetField {
                    obj: o,
                    field,
                    value: r,
                });
            }
            _ => {}
        }
    }

    fn if_stmt(&mut self, cond: &'a Expr, body: &'a [Stmt], orelse: &'a [Stmt]) {
        let c = self.expr(cond);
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
        let c = self.expr(cond);
        self.branch(c, body_b, exit);
        self.cur = body_b;
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: header,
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
        c.range_loop(var, ty, lo, hi, one, body);
        let none = Type::Prim(scepter_sema::Prim::None);
        c.finish_function(&none);
        let mut params = vec![lo, hi];
        let mut call_args = vec![start, stop];
        for (outer_id, param) in &c.captures {
            params.push(*param);
            call_args.push(*outer_id);
        }
        let mut bodies = self.sh.par_bodies.borrow_mut();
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
        true
    }

    fn for_list(&mut self, var: &'a str, iterable: &'a Expr, body: &'a [Stmt]) {
        let list = self.expr(iterable);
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
        let v = self.var(var, elem_ty);
        self.emit(Inst::ListGetUnchecked {
            dst: v,
            list: snap,
            index: i,
        });
        self.loops.push(LoopTargets {
            break_to: exit,
            continue_to: latch,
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
            ExprKind::Index { obj, index } => {
                let list = self.expr(obj);
                let i = self.expr(index);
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
        let src = self.expr(operand);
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
            let l = self.expr(left);
            self.emit(Inst::Copy { dst: res, src: l });
            let rhs_b = self.new_block();
            let end = self.new_block();
            if op == BinOp::And {
                self.branch(l, rhs_b, end);
            } else {
                self.branch(l, end, rhs_b);
            }
            self.cur = rhs_b;
            let r = self.expr(right);
            self.emit(Inst::Copy { dst: res, src: r });
            self.jump_to(end, end);
            return res;
        }
        let l = self.expr(left);
        let r = self.expr(right);
        if matches!(self.local_ty(l), Type::Tensor { .. })
            || matches!(self.local_ty(r), Type::Tensor { .. })
        {
            // Tensors are syntax-only in v0: using one is a run-time error, like the prototype.
            return self.trap_value(
                ty,
                Term::Trap {
                    code: "E0506",
                    title: format!("operator `{}` is not implemented", op.symbol()),
                    label: String::new(),
                    loc: e.span,
                },
            );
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

    /// End the current block with a trap and give back an (unreachable) value of type `ty`, so the
    /// expression can still be lowered.
    fn trap_value(&mut self, ty: Type, trap: Term) -> LocalId {
        let dst = self.temp(ty);
        self.terminate(trap);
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
        let c = self.expr(cond);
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
            Some(CallKind::Intrinsic(name)) => {
                let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
                let dst = self.temp(ty);
                self.emit(Inst::Intrinsic {
                    dst,
                    name,
                    args: vals,
                });
                dst
            }
            Some(CallKind::Value) => {
                // Calling a function value (the result of `grad`) is not implemented in v0.
                for a in args {
                    self.expr(&a.value);
                }
                self.trap_value(
                    ty,
                    Term::Trap {
                        code: "E0506",
                        title: "`grad` is not implemented in v0".to_string(),
                        label: String::new(),
                        loc: e.span,
                    },
                )
            }
            Some(CallKind::Range) | None => self.temp(ty),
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
        let simple = |which| (which, vals.clone());
        let (which, vals) = match name {
            "print" => simple(Builtin::Print),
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
            "grad" => {
                // `grad(f)` has the type of `f`; calling the result is not implemented in v0.
                return vals[0];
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
