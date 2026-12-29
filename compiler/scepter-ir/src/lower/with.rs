//! `with x as y:` (DQ-78). `__exit__` runs on every way out of the block: at its end, before `return`, `break` and `continue`, and also when an
//! error ends the program. For the last one the runtime has a list of the open blocks (`sct_with_push`).

use scepter_syntax::ast::ExprKind;

use super::python::{NONE, PY};
use super::*;

const I64: Type = Type::Prim(scepter_sema::Prim::I64);

impl<'a> FnLower<'a> {
    pub(super) fn with_block(
        &mut self,
        loc: Span,
        context: &'a Expr,
        var: Option<&'a (String, Span)>,
        body: &'a [Stmt],
    ) {
        let step = matches!(&context.kind, ExprKind::Call { func, .. }
            if matches!(&func.kind, ExprKind::Name(n) if n == "orb.step"));
        if step {
            return self.with_step(loc, body);
        }
        // A variable of its own: `with f:` must close what `f` was, also after `f = other`.
        let src = self.expr(context);
        let ty = self.local_ty(src);
        self.scopes.push(HashMap::new());
        let it = self.var(crate::sir::OPEN, ty.clone());
        self.emit(Inst::Copy { dst: it, src });
        let entered = match &ty {
            Type::Struct(name) => {
                let key = format!("{name}::__enter__");
                let ret = self.sh.checked.struct_info(name);
                let ret = ret
                    .and_then(|s| s.method("__enter__"))
                    .map(|m| erase(&m.ret));
                let dst = self.temp(ret.unwrap_or(NONE));
                self.emit(Inst::Call {
                    dst: Some(dst),
                    func: self.sh.func_ids.get(&key).copied().unwrap_or(0),
                    args: vec![it],
                    loc: context.span,
                });
                dst
            }
            _ => {
                let f = self.py_attribute(it, "__enter__", context.span);
                self.py_call_with("call", f, vec![], context.span)
            }
        };
        if let Some((name, _)) = var {
            let ty = self.local_ty(entered);
            let x = self.var(name, ty);
            self.emit(Inst::Copy {
                dst: x,
                src: entered,
            });
        }
        // From here on an error closes it.
        let func = self.closing(&ty, context.span);
        let (from, to) = (
            self.konst(I64, Const::Int(0)),
            self.konst(I64, Const::Int(1)),
        );
        self.emit(Inst::Call {
            dst: None,
            func,
            args: vec![from, to, it],
            loc: context.span,
        });
        self.withs.push(it);
        self.stmts(body);
        // After a `return` nobody gets here.
        self.leave(self.withs.len() - 1, self.tries.handlers.len(), loc);
        self.withs.pop();
        self.scopes.pop();
    }

    /// Close the innermost block.
    pub(super) fn leave_with(&mut self, loc: Span) {
        let Some(it) = self.withs.pop() else { return };
        let dst = self.temp(NONE);
        self.emit(Inst::Intrinsic {
            dst,
            name: "__with_pop".to_string(),
            args: vec![],
        });
        self.close(it, loc);
    }

    /// `it.__exit__()`
    fn close(&mut self, it: LocalId, loc: Span) {
        match self.local_ty(it) {
            Type::Struct(name) => {
                let key = format!("{name}::__exit__");
                self.emit(Inst::Call {
                    dst: None,
                    func: self.sh.func_ids.get(&key).copied().unwrap_or(0),
                    args: vec![it],
                    loc,
                });
            }
            _ => {
                let f = self.py_attribute(it, "__exit__", loc);
                let none = self.py("none", PY, vec![], loc);
                self.py_call_with("call", f, vec![none, none, none], loc);
            }
        }
    }

    /// `fn(lo, hi, it)`: what the runtime calls when an error ends the program inside of the block.
    fn closing(&mut self, ty: &Type, loc: Span) -> FuncId {
        let key = format!("__closing_{ty}");
        if let Some(id) = self.sh.callbacks.borrow().get(&key) {
            return *id;
        }
        let mut f = FnLower::new(self.sh);
        let params = vec![f.temp(I64), f.temp(I64), f.temp(ty.clone())];
        f.close(params[2], loc);
        f.terminate(Term::Return(None));
        let mut extra = self.sh.extra.borrow_mut();
        let id = (self.sh.func_ids.len() + extra.len()) as FuncId;
        let mut made = f.into_func(&key, params, NONE, loc);
        made.par_body = true;
        made.runs = Runs::Later;
        extra.push(made);
        self.sh.callbacks.borrow_mut().insert(key, id);
        id
    }
}
