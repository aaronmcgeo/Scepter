//! What Python sees of a module that was built with `--python-module` (docs/python-modules.md).
//!
//! For everything with `@export` there is a function `py -> py` here: it takes the arguments as a tuple, converts them, does its work and
//! gives an object. An argument that is wrong must not end the process, and must not leak what was converted before. So the
//! conversions here never fail: they give something harmless, the runtime remembers what was wrong, and `wrong` asks for it.
//! The call itself goes through a function of its own that is `guarded`: an error in there comes back too.

use scepter_sema::Prim;
use scepter_syntax::ast::Param;

use super::python::{F64, NONE, PY, STR};
use super::*;
use crate::sir::{Export, ExportKind, ExportParam};

const I64: Type = Type::Prim(Prim::I64);
const BOOL: Type = Type::Prim(Prim::Bool);

/// The text above a definition: `doc(where it is)`.
pub type Docs<'d> = &'d dyn Fn(Span) -> String;

struct Exporter<'a, 'd> {
    sh: &'a Shared<'a>,
    docs: Docs<'d>,
    out: Vec<Export>,
}

pub(super) fn exports<'a>(sh: &'a Shared<'a>, items: &'a [Item], docs: Docs) -> Vec<Export> {
    let mut x = Exporter {
        sh,
        docs,
        out: Vec::new(),
    };
    for item in items {
        match item {
            // Only of the main file: names of other modules have a point in them.
            Item::Func(f) if f.is_exported() && !f.name.contains('.') => {
                x.call(&f.name, "", &f.name, &f.params, f.name_span);
            }
            Item::Struct(s) if s.is_exported() && !s.name.contains('.') => x.structure(s),
            _ => {}
        }
    }
    x.out
}

impl<'a> Exporter<'a, '_> {
    fn add(&mut self, mut e: Export, f: FnLower, args: LocalId, span: Span) {
        let mut extra = self.sh.extra.borrow_mut();
        e.func = (self.sh.func_ids.len() + extra.len()) as FuncId;
        let name = format!("__export_{}_{}", self.out.len(), e.name);
        extra.push(f.into_func(&name, vec![args], PY, span));
        self.out.push(e);
    }

    /// A function (`owner`: "") or a method.
    fn call(&mut self, key: &str, owner: &str, name: &str, params: &'a [Param], span: Span) {
        let checked = self.sh.checked;
        let sig = match owner {
            "" => checked.func(key).cloned(),
            _ => checked
                .struct_info(owner)
                .and_then(|s| s.method(name))
                .cloned(),
        };
        let Some(sig) = sig else { return };
        let mut types = sig.params.clone();
        let mut names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
        if names.first().is_some_and(|n| n == "self") {
            // The signature of a method does not name it.
            if types.len() < names.len() {
                types.insert(0, Type::Struct(owner.to_string()));
            }
            names[0] = "self".to_string();
        }
        let given: Vec<ExportParam> = names
            .iter()
            .zip(&types)
            .map(|(n, t)| ExportParam {
                name: n.clone(),
                ty: t.to_string(),
                optional: false,
            })
            .collect();
        let e = Export {
            kind: match owner {
                "" => ExportKind::Function,
                _ => ExportKind::Method,
            },
            owner: owner.to_string(),
            name: name.to_string(),
            params: given,
            ret: sig.ret.to_string(),
            doc: (self.docs)(span),
            func: 0,
        };
        let func = self.sh.func_ids.get(key).copied().unwrap_or(0);
        let (f, args) = wrapper(self.sh, name, func, &names, &types, &sig.ret, span);
        self.add(e, f, args, span);
    }

    fn structure(&mut self, s: &'a scepter_syntax::ast::StructDef) {
        let Some(info) = self.sh.checked.struct_info(&s.name).cloned() else {
            return;
        };
        let owner = s.name.clone();
        let ty = Type::Struct(owner.clone());
        let part = |kind, name: &str, params, ret: String, doc| Export {
            kind,
            owner: owner.clone(),
            name: name.to_string(),
            params,
            ret,
            doc,
            func: 0,
        };
        let me = || ExportParam {
            name: "self".to_string(),
            ty: owner.clone(),
            optional: false,
        };

        // Point(x, y)
        let params = info
            .fields
            .iter()
            .map(|(n, t)| ExportParam {
                name: n.clone(),
                ty: t.to_string(),
                optional: info.defaults.contains(n),
            })
            .collect();
        let doc = (self.docs)(s.span);
        let e = part(ExportKind::New, &owner, params, owner.clone(), doc);
        let mut f = FnLower::new(self.sh);
        let args = f.temp(PY);
        let end = f.new_block();
        let mut fields = Vec::new();
        for (i, (n, t)) in info.fields.iter().enumerate() {
            let t = erase(t);
            let default = s.fields.iter().find(|f| f.name == *n);
            let value = match default.and_then(|f| f.default.as_ref()) {
                Some(d) => f.or_default((args, end), i, n, &t, d, s.name_span),
                None => {
                    let o = f.argument(args, i, &t, s.name_span);
                    f.strict(o, n, &t, s.name_span)
                }
            };
            fields.push(value);
        }
        f.stop_if_wrong(end, s.name_span);
        let dst = f.temp(ty.clone());
        f.emit(Inst::NewStruct {
            dst,
            fields,
            on_stack: false,
        });
        self.finish(e, f, args, dst, end, s.name_span);

        for (i, (n, t)) in info.fields.iter().enumerate() {
            let span = s
                .fields
                .iter()
                .find(|f| f.name == *n)
                .map_or(s.span, |f| f.span);
            let t = erase(t);
            let doc = (self.docs)(span);
            // p.x
            let e = part(ExportKind::Get, n, vec![me()], t.to_string(), doc);
            let (mut f, args, this, end) = self.with_self(&owner, span);
            let dst = f.temp(t.clone());
            f.emit(Inst::GetField {
                dst,
                obj: this,
                field: i,
            });
            self.finish(e, f, args, dst, end, span);
            if n.starts_with('_') {
                continue; // only for copies (`__reduce__` in the runtime)
            }
            // p.x = value
            let value = ExportParam {
                name: n.clone(),
                ty: t.to_string(),
                optional: false,
            };
            let e = part(
                ExportKind::Set,
                n,
                vec![me(), value],
                "None".to_string(),
                String::new(),
            );
            let (mut f, args, this, end) = self.with_self(&owner, span);
            let o = f.argument(args, 1, &t, span);
            let value = f.strict(o, n, &t, span);
            f.stop_if_wrong(end, span);
            f.emit(Inst::SetField {
                obj: this,
                field: i,
                value,
            });
            let dst = f.konst(NONE, Const::None);
            self.finish(e, f, args, dst, end, span);
        }

        // repr(p): what `print` shows
        let e = part(
            ExportKind::Show,
            "__repr__",
            vec![me()],
            "str".to_string(),
            String::new(),
        );
        let (mut f, args, this, end) = self.with_self(&owner, s.span);
        let dst = f.temp(STR);
        f.emit(Inst::Builtin {
            dst: Some(dst),
            which: Builtin::Str,
            args: vec![this],
            loc: s.span,
        });
        self.finish(e, f, args, dst, end, s.span);

        for m in &s.methods {
            if !m.name.starts_with('_') {
                let key = format!("{owner}::{}", m.name);
                self.call(&key, &owner, &m.name, &m.params, m.name_span);
            }
        }
    }

    /// The beginning of what belongs to a struct: its first argument.
    fn with_self(&self, owner: &str, span: Span) -> (FnLower<'a>, LocalId, LocalId, BlockId) {
        let mut f = FnLower::new(self.sh);
        let args = f.temp(PY);
        let ty = Type::Struct(owner.to_string());
        let o = f.argument(args, 0, &ty, span);
        let this = f.strict(o, "self", &ty, span);
        let end = f.new_block();
        f.stop_if_wrong(end, span);
        (f, args, this, end)
    }

    /// Give `value` back; at `end`, when something was wrong, nothing.
    fn finish(
        &mut self,
        e: Export,
        mut f: FnLower<'a>,
        args: LocalId,
        value: LocalId,
        end: BlockId,
        span: Span,
    ) {
        let object = f.make_object(value, span);
        f.terminate(Term::Return(Some(object)));
        f.cur = end;
        let nothing = f.py("none", PY, vec![], span);
        f.terminate(Term::Return(Some(nothing)));
        self.add(e, f, args, span);
    }
}

/// `fn(arguments: py) -> py`: converts them, calls `func`, and converts the result. Also for functions that a module gives to Python.
pub(super) fn wrapper<'a>(
    sh: &'a Shared<'a>,
    name: &str,
    func: FuncId,
    names: &[String],
    types: &[Type],
    ret: &Type,
    span: Span,
) -> (FnLower<'a>, LocalId) {
    let body = guarded(sh, name, types, ret, span, |f, args| {
        let value = f.temp(erase(ret));
        f.emit(Inst::Call {
            dst: Some(value),
            func,
            args,
            loc: span,
        });
        value
    });
    let mut f = FnLower::new(sh);
    let args = f.temp(PY);
    let mut values = Vec::new();
    for (i, (n, t)) in names.iter().zip(types).enumerate() {
        let t = erase(t);
        let o = f.argument(args, i, &t, span);
        values.push(f.strict(o, n, &t, span));
    }
    let end = f.new_block();
    f.stop_if_wrong(end, span);
    let ret = erase(ret);
    let result = f.run_guarded(body, values, &ret, end, span);
    let object = f.give(result, span);
    f.terminate(Term::Return(Some(object)));
    f.cur = end;
    let nothing = f.py("none", PY, vec![], span);
    f.terminate(Term::Return(Some(nothing)));
    (f, args)
}

/// How the result comes from the guarded function to its wrapper.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// There is none.
    Nothing,
    /// A number: the runtime keeps it, which costs nothing.
    Int,
    Float,
    /// In a list of one, which can hold everything.
    List,
}

impl Way {
    fn of(ret: &Type) -> Way {
        match ret {
            Type::Prim(Prim::None) => Way::Nothing,
            Type::Prim(p) if p.is_float() => Way::Float,
            Type::Prim(p) if p.is_int() && *p != Prim::U64 => Way::Int,
            _ => Way::List,
        }
    }
}

/// `fn(lo, hi, arguments..., out)`: does `work` and gives the result to the runtime, or puts it into the list `out`. The runtime
/// gives the lock of Python back around it if `lo` is 0 (scepter_vizier::short), and comes back from it even when an error ends it.
fn guarded<'a>(
    sh: &'a Shared<'a>,
    name: &str,
    types: &[Type],
    ret: &Type,
    span: Span,
    work: impl FnOnce(&mut FnLower<'a>, Vec<LocalId>) -> LocalId,
) -> FuncId {
    let mut f = FnLower::new(sh);
    let mut params = vec![f.temp(I64), f.temp(I64)];
    let args: Vec<LocalId> = types.iter().map(|t| f.temp(erase(t))).collect();
    params.extend(&args);
    let way = Way::of(&erase(ret));
    let out = f.temp(Type::list(erase(ret)));
    if way == Way::List {
        params.push(out);
    }
    let value = work(&mut f, args);
    match way {
        Way::Nothing => {}
        Way::Int => {
            let value = f.widened(value, I64, span);
            f.py("keep_int", NONE, vec![value], span);
        }
        Way::Float => {
            let value = f.widened(value, F64, span);
            f.py("keep_float", NONE, vec![value], span);
        }
        Way::List => f.emit(Inst::ListAppend { list: out, value }),
    }
    f.terminate(Term::Return(None));
    let mut extra = sh.extra.borrow_mut();
    let id = (sh.func_ids.len() + extra.len()) as FuncId;
    let mut made = f.into_func(&format!("__run_{id}_{name}"), params, NONE, span);
    made.par_body = true;
    made.runs = Runs::Guarded;
    extra.push(made);
    id
}

/// Can nothing go wrong in this default value?
fn harmless(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int { .. } | ExprKind::Float { .. } | ExprKind::Str(_) => true,
        ExprKind::Bool(_) | ExprKind::None | ExprKind::Name(_) => true,
        ExprKind::List(items) => items.iter().all(harmless),
        ExprKind::Unary {
            op: UnOp::Neg,
            operand,
        } => {
            matches!(operand.kind, ExprKind::Int { .. } | ExprKind::Float { .. })
        }
        _ => false,
    }
}

impl<'a> FnLower<'a> {
    /// An argument that will be converted to a `ty`. If nothing of Python stays in that, it is only looked at.
    fn argument(&mut self, args: LocalId, i: usize, ty: &Type, loc: Span) -> LocalId {
        let i = self.konst(I64, Const::Int(i as i128));
        let keeps = ty.holds_object(&|_| vec![PY]);
        let op = if keeps { "argument" } else { "peek" };
        self.py(op, PY, vec![args, i], loc)
    }

    /// The object `o` as a `ty`, or a harmless value after something that is no `ty`.
    fn strict(&mut self, o: LocalId, name: &str, ty: &Type, loc: Span) -> LocalId {
        let label = self.konst(STR, Const::Str(name.to_string()));
        let before = self.label.replace(label);
        let v = self.of_object(o, ty, loc);
        self.label = before;
        v
    }

    /// Calls `body`, a guarded function, and goes to `end` if something in there went wrong. Gives its result.
    fn run_guarded(
        &mut self,
        body: FuncId,
        mut values: Vec<LocalId>,
        ret: &Type,
        end: BlockId,
        span: Span,
    ) -> LocalId {
        let way = Way::of(ret);
        let (from, to) = (
            self.konst(I64, Const::Int(0)),
            self.konst(I64, Const::Int(1)),
        );
        let mut all = vec![from, to];
        all.append(&mut values);
        let out = self.temp(Type::list(ret.clone()));
        if way == Way::List {
            self.emit(Inst::NewList {
                dst: out,
                elems: vec![],
            });
            all.push(out);
        }
        self.emit(Inst::Call {
            dst: None,
            func: body,
            args: all,
            loc: span,
        });
        self.stop_if_wrong(end, span);
        match way {
            Way::Nothing => self.konst(NONE, Const::None),
            Way::Int => self.py("kept_int", I64, vec![], span),
            Way::Float => self.py("kept_float", F64, vec![], span),
            Way::List => {
                // Taken out of the list, so that nobody else holds it: a tensor can be given away then.
                let result = self.temp(ret.clone());
                self.emit(Inst::ListMethod {
                    dst: result,
                    method: "pop".to_string(),
                    list: out,
                    args: vec![],
                    loc: span,
                });
                result
            }
        }
    }

    /// An argument that may be missing. The default value can call functions, so it is `guarded` like a call: an error, a `with` or
    /// a `try` in there then work as everywhere else.
    fn or_default(
        &mut self,
        (args, end_of_all): (LocalId, BlockId),
        i: usize,
        name: &str,
        ty: &Type,
        default: &'a Expr,
        loc: Span,
    ) -> LocalId {
        let out = self.temp(ty.clone());
        let at = self.konst(I64, Const::Int(i as i128));
        let given = self.py("given", BOOL, vec![args, at], loc);
        let (there, missing, end) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(given, there, missing);
        self.cur = there;
        let o = self.argument(args, i, ty, loc);
        let src = self.strict(o, name, ty, loc);
        self.emit(Inst::Copy { dst: out, src });
        self.jump_to(end, missing);
        let src = if harmless(default) {
            self.expr(default)
        } else {
            let body = guarded(self.sh, name, &[], ty, loc, |f, _| {
                let value = f.temp(ty.clone());
                let src = f.expr(default);
                f.emit(Inst::Copy { dst: value, src });
                value
            });
            let v = self.run_guarded(body, vec![], ty, end_of_all, loc);
            self.widened(v, ty.clone(), loc)
        };
        self.emit(Inst::Copy { dst: out, src });
        self.jump_to(end, end);
        out
    }

    /// Go to `end` if a conversion or a call went wrong.
    fn stop_if_wrong(&mut self, end: BlockId, loc: Span) {
        let wrong = self.py("wrong", BOOL, vec![], loc);
        let go_on = self.new_block();
        self.branch(wrong, end, go_on);
        self.cur = go_on;
    }

    /// The result of a function: a tensor that nobody else has can be written by Python.
    fn give(&mut self, v: LocalId, loc: Span) -> LocalId {
        match self.local_ty(v) {
            Type::Tensor { .. } => self.py("give_numpy", PY, vec![v], loc),
            _ => self.make_object(v, loc),
        }
    }
}
