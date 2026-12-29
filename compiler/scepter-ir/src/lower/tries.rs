//! `try: ... except PyError as e:`, for exceptions of Python (DQ-76).
//!
//! Nothing jumps. Inside of a `try` an operation of Python that goes wrong keeps the exception in the runtime and gives something
//! harmless. The code looks after each of them whether there is one, and goes to the `except`: on the way it closes the `with` blocks, and
//! reference counting sees ordinary branches, so nothing is lost. A function that is called there does the same, and returns. Only functions
//! that a `try` can reach look for exceptions (`Checked.in_try`); the others stay as they are.

use scepter_sema::{PY_ERROR, Prim};

use super::python::{NONE, PY, STR};
use super::*;

const BOOL: Type = Type::Prim(Prim::Bool);

/// Operations of Python that cannot raise anything.
const SAFE: [&str; 21] = [
    "there",
    "is_none",
    "failed",
    "wrong",
    "given",
    "hold",
    "let_go",
    "none",
    "from_int",
    "from_uint",
    "from_float",
    "from_bool",
    "from_str",
    "error_kind",
    "error_message",
    "error_traceback",
    "try",
    "end_try",
    "raised",
    "caught",
    "try_call",
];

#[derive(Clone, Copy)]
pub(super) struct Handler {
    /// The block with the `except`.
    block: BlockId,
    /// The `with` blocks that were open at the `try`.
    withs: usize,
    holds: usize,
}

#[derive(Default)]
pub(super) struct Tries {
    pub handlers: Vec<Handler>,
    /// This function stops and returns when there is an exception. What it returns otherwise.
    pub raises: Option<Type>,
    /// How often the lock of Python is held (`hold`).
    pub holds: usize,
    /// On the way to a handler: whatever happens there does not count.
    leaving: bool,
}

impl<'a> FnLower<'a> {
    pub(super) fn try_block(
        &mut self,
        loc: Span,
        body: &'a [Stmt],
        var: Option<&'a (String, Span)>,
        handler: &'a [Stmt],
    ) {
        self.py("try", NONE, vec![], loc);
        let (caught, end) = (self.new_block(), self.new_block());
        self.tries.handlers.push(Handler {
            block: caught,
            withs: self.withs.len(),
            holds: self.tries.holds,
        });
        self.block(body);
        self.leave(self.withs.len(), self.tries.handlers.len() - 1, loc);
        self.tries.handlers.pop();
        self.jump_to(end, caught);
        let error = self.py("caught", PY, vec![], loc);
        self.scopes.push(HashMap::new());
        if let Some((name, _)) = var {
            let src = self.described(error, loc);
            let dst = self.var(name, Type::Struct(PY_ERROR.to_string()));
            self.emit(Inst::Copy { dst, src });
        }
        self.stmts(handler);
        self.scopes.pop();
        self.jump_to(end, end);
    }

    /// An exception as a `PyError`.
    pub(super) fn described(&mut self, error: LocalId, loc: Span) -> LocalId {
        let fields = ["error_kind", "error_message", "error_traceback"]
            .map(|op| self.py(op, STR, vec![error], loc));
        let dst = self.temp(Type::Struct(PY_ERROR.to_string()));
        self.emit(Inst::NewStruct {
            dst,
            fields: fields.to_vec(),
            on_stack: false,
        });
        dst
    }

    /// Before a jump out of blocks: close every `with` but the first `withs`, and end every `try` but the first `tries`, from the
    /// inside out. An exception in an `__exit__` belongs to the `try` around it.
    pub(super) fn leave(&mut self, withs: usize, tries: usize, loc: Span) {
        if self.blocks[self.cur as usize].1.is_some() {
            return;
        }
        let before = (self.withs.clone(), self.tries.handlers.clone());
        loop {
            let inner = self.tries.handlers.last().map(|h| h.withs);
            if self.tries.handlers.len() > tries && inner >= Some(self.withs.len()) {
                self.tries.handlers.pop();
                self.py("end_try", NONE, vec![], loc);
            } else if self.withs.len() > withs {
                self.leave_with(loc);
            } else {
                break;
            }
        }
        (self.withs, self.tries.handlers) = before;
    }

    /// Is there somebody who looks for exceptions, and can this one leave one behind?
    pub(super) fn can_raise(&self, inst: &Inst) -> bool {
        if self.tries.leaving || self.tries.handlers.is_empty() && self.tries.raises.is_none() {
            return false;
        }
        match inst {
            Inst::Py { op, .. } => !SAFE.contains(op),
            Inst::Call { func, .. } => self.sh.in_try.contains(func),
            // A module writes with Python.
            Inst::Builtin {
                which: Builtin::Print,
                ..
            } if self.sh.is_module => true,
            Inst::Intrinsic { name, .. } if name == "__eprint" || name == "__write" => {
                self.sh.is_module
            }
            // `__str__` of an object
            Inst::Builtin {
                which: Builtin::Print | Builtin::Str,
                args,
                ..
            } => args.iter().any(|a| self.holds_object(*a)),
            _ => false,
        }
    }

    /// The arguments of `print` where an exception is caught: an object that cannot be shown stops it before anything is printed.
    pub(super) fn shown_first(&mut self, args: Vec<LocalId>, loc: Span) -> Vec<LocalId> {
        let one = |f: &mut Self, a: LocalId| {
            let text = Inst::Builtin {
                dst: None,
                which: Builtin::Str,
                args: vec![a],
                loc,
            };
            if !f.can_raise(&text) {
                return a;
            }
            let dst = f.temp(STR);
            f.emit(Inst::Builtin {
                dst: Some(dst),
                which: Builtin::Str,
                args: vec![a],
                loc,
            });
            dst
        };
        args.into_iter().map(|a| one(self, a)).collect()
    }

    pub(super) fn holds_object(&self, x: LocalId) -> bool {
        let checked = self.sh.checked;
        let inside = |name: &str| -> Vec<Type> {
            let fields = checked
                .struct_info(name)
                .map(|s| s.fields.iter().map(|f| f.1.clone()));
            let all = checked.enums.iter().filter(|e| e.name == name);
            let payloads = all.flat_map(|e| e.variants.iter().flat_map(|v| v.1.clone()));
            fields.into_iter().flatten().chain(payloads).collect()
        };
        self.local_ty(x).holds_object(&inside)
    }

    pub(super) fn look_for_exception(&mut self) {
        let loc = Span::default();
        let raised = self.py("raised", BOOL, vec![], loc);
        let (out, on) = (self.new_block(), self.new_block());
        self.branch(raised, out, on);
        self.cur = out;
        let handler = self.tries.handlers.last().copied();
        let (withs, holds) = handler.map_or((0, 0), |h| (h.withs, h.holds));
        self.tries.leaving = true;
        for _ in holds..self.tries.holds {
            self.py("let_go", NONE, vec![], loc);
        }
        let before = self.withs.clone();
        while self.withs.len() > withs {
            // Aside, because `__exit__` may use Python too. If another exception comes out of it, the first one stays.
            let error = self.py("set_aside", PY, vec![], loc);
            self.leave_with(loc);
            self.py("put_back", NONE, vec![error], loc);
        }
        self.withs = before;
        let term = match handler {
            Some(h) => Term::Jump(h.block),
            None => {
                let ty = self.tries.raises.clone().unwrap_or(NONE);
                Term::Return(self.anything(ty))
            }
        };
        self.tries.leaving = false;
        self.terminate(term);
        self.cur = on;
    }

    /// Something to return that nobody looks at.
    fn anything(&mut self, ty: Type) -> Option<LocalId> {
        let value = match &ty {
            Type::Prim(Prim::None) => return None,
            Type::Prim(Prim::Str) => Const::Str(String::new()),
            Type::Prim(Prim::Bool) => Const::Bool(false),
            Type::Prim(Prim::Py) => return Some(self.py("none", PY, vec![], Span::default())),
            Type::Prim(p) if p.is_float() => Const::Float(0.0),
            Type::Prim(_) => Const::Int(0),
            _ => Const::Empty,
        };
        Some(self.konst(ty, value))
    }
}
