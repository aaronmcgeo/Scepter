//! One lock for several operations on objects of Python.
//!
//! Every operation takes the lock of Python and gives it back, and that costs more than most operations do. `f(x.a, 1)` is three of
//! them in a row, with nothing between that takes time. So the lock is taken once around such a row: `hold` and `let_go`.

use std::collections::HashSet;

use scepter_ir::{Builtin, Func, Inst, LocalId, Program};
use scepter_sema::{Prim, Type};
use scepter_syntax::source::Span;

/// What may stand between two operations: it takes no time, waits for nothing and calls nobody.
fn light(f: &Func, i: &Inst) -> bool {
    match i {
        Inst::Py { .. }
        | Inst::Const { .. }
        | Inst::Unary { .. }
        | Inst::Convert { .. }
        | Inst::Dup { .. }
        | Inst::Forget { .. }
        | Inst::LoadGlobal { .. }
        | Inst::GetField { .. } => true,
        Inst::Copy { dst: l, .. } | Inst::Move { dst: l, .. } | Inst::Drop { src: l } => {
            matches!(f.ty(*l), Type::Prim(_))
        }
        Inst::Binary { lhs, .. } => matches!(f.ty(*lhs), Type::Prim(p) if *p != Prim::Str),
        _ => false,
    }
}

/// Does it need the lock?
fn locks(f: &Func, i: &Inst) -> bool {
    match i {
        Inst::Py { op, .. } => !matches!(
            *op,
            "there"
                | "is_none"
                | "failed"
                | "wrong"
                | "given"
                | "raised"
                | "try"
                | "end_try"
                | "keep_int"
                | "kept_int"
                | "keep_float"
                | "kept_float"
        ),
        Inst::Drop { src } => *f.ty(*src) == Type::Prim(Prim::Py),
        _ => false,
    }
}

/// Which instructions can run code of Python. That can call any function of the program, and in a module other threads can too: nothing
/// that was read from a list or a struct before is sure to be there afterwards.
pub struct Calls {
    used: bool,
    module: bool,
    /// The structs and enums with an object of Python in them.
    holders: HashSet<String>,
}

impl Calls {
    pub fn of(p: &Program) -> Calls {
        let inside = |name: &str| -> Vec<Type> {
            let s = p.structs.iter().filter(|s| s.name == name);
            let e = p.enums.iter().filter(|e| e.name == name);
            let fields = s.flat_map(|s| s.fields.iter().map(|f| f.1.clone()));
            let payloads = e.flat_map(|e| e.variants.iter().flat_map(|v| v.1.clone()));
            fields.chain(payloads).collect()
        };
        let names = p.structs.iter().map(|s| &s.name);
        let names = names.chain(p.enums.iter().map(|e| &e.name));
        let holders = names
            .filter(|n| Type::Struct((*n).clone()).holds_object(&inside))
            .cloned()
            .collect();
        let py = Type::Prim(Prim::Py);
        let has = |f: &Func| f.locals.iter().any(|l| l.ty == py);
        Calls {
            used: p.exports.is_some() || p.funcs.iter().any(has),
            module: p.exports.is_some(),
            holders,
        }
    }

    pub fn by(&self, i: &Inst, f: &Func) -> bool {
        let shows = |args: &[LocalId]| {
            let inside = |name: &str| match self.holders.contains(name) {
                true => vec![Type::Prim(Prim::Py)],
                false => vec![],
            };
            args.iter().any(|a| f.ty(*a).holds_object(&inside))
        };
        match i {
            _ if !self.used => false,
            Inst::Py { .. } => true,
            // `__str__`; and a module writes to `sys.stdout`.
            Inst::Builtin { which, args, .. } => match which {
                Builtin::Print => self.module || shows(args),
                Builtin::Str => shows(args),
                _ => false,
            },
            Inst::Intrinsic { name, .. } => {
                self.module && (name == "__eprint" || name == "__write")
            }
            // Its memory can belong to an array.
            Inst::Drop { src } => matches!(f.ty(*src), Type::Tensor { .. } | Type::Prim(Prim::Py)),
            Inst::TensorUpdate { .. } => true,
            _ => false,
        }
    }
}

pub fn hold_together(p: &mut Program) {
    for f in &mut p.funcs {
        if !f.locals.iter().any(|l| l.ty == Type::Prim(Prim::Py)) {
            continue;
        }
        let mut nothing: Option<LocalId> = None;
        for b in 0..f.blocks.len() {
            let mut out = Vec::with_capacity(f.blocks[b].insts.len());
            let mut insts = std::mem::take(&mut f.blocks[b].insts)
                .into_iter()
                .peekable();
            while insts.peek().is_some() {
                let mut run = Vec::new();
                while let Some(i) = insts.next_if(|i| light(f, i)) {
                    run.push(i);
                }
                let first = run.iter().position(|i| locks(f, i));
                let last = run.iter().rposition(|i| locks(f, i));
                if let (Some(first), Some(last)) = (first, last)
                    && first < last
                {
                    let dst = *nothing.get_or_insert_with(|| {
                        f.locals.push(scepter_ir::Local {
                            name: String::new(),
                            ty: Type::Prim(Prim::None),
                            is_temp: true,
                        });
                        (f.locals.len() - 1) as LocalId
                    });
                    run.insert(last + 1, lock("let_go", dst));
                    run.insert(first, lock("hold", dst));
                }
                out.extend(run);
                out.extend(insts.next());
            }
            f.blocks[b].insts = out;
        }
    }
}

fn lock(op: &'static str, dst: LocalId) -> Inst {
    Inst::Py {
        dst,
        op,
        args: vec![],
        func: None,
        loc: Span::default(),
    }
}
