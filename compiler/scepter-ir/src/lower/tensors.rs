//! Lowering of tensor expressions, shape checks and gradient calls (docs/tensors.md, docs/grad.md).

use super::*;
use crate::heap::erase;
use crate::sir::{GradOf, Runs};
use scepter_sema::{Dim, Prim};

/// The primitive behind an operator.
fn op_name(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Pow => "pow",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
        BinOp::Eq => "eq",
        BinOp::Ne => "ne",
        _ => "matmul",
    }
}

fn dtype(t: &Type) -> Option<Prim> {
    match t {
        Type::Tensor { dtype, .. } => Some(*dtype),
        _ => None,
    }
}

impl<'a> FnLower<'a> {
    pub(super) fn is_tensor(&self, l: LocalId) -> bool {
        dtype(&self.locals[l as usize].ty).is_some()
    }

    pub(super) fn tensor_op(
        &mut self,
        op: &'static str,
        ty: Type,
        args: Vec<LocalId>,
        ints: Vec<i64>,
        loc: Span,
    ) -> LocalId {
        let dst = self.temp(ty);
        self.emit(Inst::Tensor {
            dst: Some(dst),
            op,
            args,
            ints,
            loc,
        });
        dst
    }

    /// `x` as an operand next to a tensor of `p`: a number becomes a tensor without dimensions.
    fn operand(&mut self, x: LocalId, p: Prim, loc: Span) -> LocalId {
        if self.is_tensor(x) {
            return x;
        }
        let ty = Type::Tensor {
            dtype: p,
            dims: vec![],
        };
        self.tensor_op("scalar", ty, vec![x], vec![], loc)
    }

    /// `l op r` where one side is a tensor.
    pub(super) fn tensor_binary(
        &mut self,
        op: BinOp,
        l: LocalId,
        r: LocalId,
        ty: Type,
        loc: Span,
    ) -> LocalId {
        let p = dtype(&ty)
            .or_else(|| dtype(&self.local_ty(l)))
            .or_else(|| dtype(&self.local_ty(r)))
            .unwrap_or(Prim::F32);
        let args = vec![self.operand(l, p, loc), self.operand(r, p, loc)];
        self.tensor_op(op_name(op), ty, args, vec![], loc)
    }

    fn as_i64(&mut self, x: LocalId, loc: Span) -> LocalId {
        if self.local_ty(x) == Self::i64_ty() {
            return x;
        }
        let dst = self.temp(Self::i64_ty());
        self.emit(Inst::Convert {
            dst,
            src: x,
            name: "i64".to_string(),
            loc,
        });
        dst
    }

    /// A call of a primitive, resolved by the checker.
    pub(super) fn tensor_call(
        &mut self,
        e: &'a Expr,
        func: &'a Expr,
        args: &'a [Arg],
        kind: (&'static str, Vec<usize>, Vec<i64>, bool),
    ) -> LocalId {
        let (op, which, ints, method) = kind;
        let mut all: Vec<&'a Expr> = Vec::new();
        if method && let ExprKind::Attribute { obj, .. } = &func.kind {
            all.push(obj);
        }
        all.extend(args.iter().map(|a| &a.value));
        // The arguments run in the order they are written; the primitive wants its own order.
        let mut order = which.clone();
        order.sort_unstable();
        let done: HashMap<usize, LocalId> =
            order.iter().map(|k| (*k, self.expr(all[*k]))).collect();
        let mut vals: Vec<LocalId> = which.iter().map(|k| done[k]).collect();
        let ty = self.ty(e);
        let elementwise = matches!(op, "maximum" | "minimum" | "pow" | "where");
        let tensors: Vec<Prim> = vals
            .iter()
            .skip(usize::from(op == "where"))
            .filter_map(|v| dtype(&self.locals[*v as usize].ty))
            .collect();
        for v in &mut vals {
            if elementwise {
                *v = self.operand(*v, tensors.first().copied().unwrap_or(Prim::F32), e.span);
            } else if self.locals[*v as usize].ty.is_int() {
                *v = self.as_i64(*v, e.span);
            }
        }
        self.tensor_op(op, ty, vals, ints, e.span)
    }

    /// Stop with E0511 unless `x` has shape `dims`. Names stand for the variables of the function.
    pub(super) fn check_shape(&mut self, x: LocalId, dims: &[Dim], loc: Span) {
        let mut ints = vec![-1];
        let mut args = vec![x];
        for (k, d) in dims.iter().enumerate() {
            match d {
                Dim::Size(n) => ints.push(*n as i64),
                Dim::Dyn => ints.push(-1),
                Dim::Rest(_) => ints[0] = k as i64,
                Dim::Name(n) => match self.lookup(n) {
                    Some(v) => {
                        ints.push(-1 - args.len() as i64);
                        args.push(v);
                    }
                    None => ints.push(-1),
                },
            }
        }
        self.emit(Inst::Tensor {
            dst: None,
            op: "check",
            args,
            ints,
            loc,
        });
    }

    /// At the start of a function: check its tensor parameters, and give the dimension variables their
    /// values.
    pub(super) fn enter(&mut self, params: &[(LocalId, Span)]) {
        for (p, span) in params {
            let Type::Tensor { dims, .. } = self.local_ty(*p) else {
                continue;
            };
            if dims.iter().all(|d| matches!(d, Dim::Rest(_))) {
                continue;
            }
            self.check_shape(*p, &dims, *span);
            let rest = dims.iter().position(|d| matches!(d, Dim::Rest(_)));
            for (k, d) in dims.iter().enumerate() {
                let Dim::Name(n) = d else { continue };
                if self.scopes[0].contains_key(n) || self.sh.global_ids.contains_key(n) {
                    continue;
                }
                let axis = if rest.is_some_and(|r| k > r) {
                    k as i64 - dims.len() as i64
                } else {
                    k as i64
                };
                let v = self.tensor_op("size", Self::i64_ty(), vec![*p], vec![axis], *span);
                self.scopes[0].insert(n.clone(), v);
            }
            // A name used twice in one shape was not known at the first check.
            let twice = |n: &Dim| dims.iter().filter(|d| *d == n).count() > 1;
            if dims.iter().any(|d| matches!(d, Dim::Name(_)) && twice(d)) {
                self.check_shape(*p, &dims, *span);
            }
        }
    }

    /// `grad(f)(args)`: a call of a function that Vizier will write.
    pub(super) fn grad_call(
        &mut self,
        e: &'a Expr,
        args: &'a [Arg],
        func: &str,
        wrt: Vec<usize>,
        record: bool,
    ) -> LocalId {
        let vals: Vec<LocalId> = args.iter().map(|a| self.expr(&a.value)).collect();
        let ty = self.ty(e);
        let ret = erase(&ty);
        let of = GradOf {
            func: self.sh.func_ids.get(func).copied().unwrap_or(0),
            wrt,
            record,
        };
        let mut bodies = self.sh.extra.borrow_mut();
        let known = bodies
            .iter()
            .position(|f| f.grad_of.as_ref() == Some(&of) && f.ret == ret);
        let k = known.unwrap_or_else(|| {
            let sig = self.sh.checked.func(func);
            let params: Vec<Type> = sig.map_or(vec![], |s| s.params.clone());
            let local = |ty: &Type| Local {
                name: String::new(),
                ty: erase(ty),
                is_temp: false,
            };
            let name = format!("grad{}.{func}", bodies.len());
            bodies.push(Func {
                name,
                params: (0..params.len() as LocalId).collect(),
                ret,
                locals: params.iter().map(local).collect(),
                blocks: vec![Block {
                    insts: vec![],
                    term: Term::Unreachable,
                    origin: None,
                }],
                span: e.span,
                par_body: false,
                runs: Runs::Loop,
                fast_loops: vec![],
                grad_of: Some(of),
            });
            bodies.len() - 1
        });
        drop(bodies);
        let dst = self.temp(ty);
        self.emit(Inst::Call {
            dst: Some(dst),
            func: (self.sh.func_ids.len() + k) as FuncId,
            args: vals,
            loc: e.span,
        });
        dst
    }

    pub(super) fn with_step(&mut self, loc: Span, body: &'a [Stmt]) {
        for op in ["step_begin", "step_end"] {
            self.emit(Inst::Tensor {
                dst: None,
                op,
                args: vec![],
                ints: vec![],
                loc,
            });
            if op == "step_begin" {
                self.block(body);
            }
        }
    }
}
