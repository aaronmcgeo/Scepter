//! SIR: Scepter's intermediate representation.
//!
//! A program is a list of functions. A function is a list of **basic blocks**; a block is a list of
//! instructions that always run one after the other, ended by exactly one **terminator** (jump,
//! branch, switch, return, trap). There are no nested expressions and no structured control flow:
//! `if`, `while`, `for`, `match`, `and`, `or` and `?:` are all blocks and jumps.
//!
//! Values live in **locals**. A local is either a *variable* (a name from the source, assigned any
//! number of times) or a *temporary* (made by the lowering, assigned once). Every local has a
//! `Type` from the checker, so each instruction is typed by the locals it reads and writes.
//!
//! Instructions that can fail at run time (overflow, division by zero, bad index) carry a `Span`,
//! the place in the source that the error message points at.

use std::fmt::{self, Write as _};

use scepter_sema::Type;
use scepter_syntax::ast::{BinOp, UnOp};
use scepter_syntax::source::Span;

pub type LocalId = u32;
pub type BlockId = u32;
pub type FuncId = u32;
pub type ConstId = u32;

/// A constant value in an instruction. Its type is the type of the destination local.
#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    /// An integer of any integer type, or (after the checker's decision) written as an int.
    Int(i128),
    /// A float; for `f32` the value is rounded to 32 bits when the C code is written.
    Float(f64),
    Bool(bool),
    Str(String),
    None,
}

/// The built-in functions that stay calls in the SIR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    /// `print(a, b, ...)`: each argument is printed by its type.
    Print,
    /// `str(x)`.
    Str,
    /// `len(x)` of a list or a str.
    Len,
    Abs,
    Min,
    Max,
    Sqrt,
}

impl Builtin {
    pub fn name(self) -> &'static str {
        match self {
            Builtin::Print => "print",
            Builtin::Str => "str",
            Builtin::Len => "len",
            Builtin::Abs => "abs",
            Builtin::Min => "min",
            Builtin::Max => "max",
            Builtin::Sqrt => "sqrt",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inst {
    /// `dst = constant`
    Const { dst: LocalId, value: Const },
    /// `dst = src` (same type)
    Copy { dst: LocalId, src: LocalId },
    /// `dst = -src` or `~src` or `not src`. Negation is checked for overflow.
    Unary {
        dst: LocalId,
        op: UnOp,
        src: LocalId,
        loc: Span,
    },
    /// `dst = lhs op rhs` on two values of the same primitive type. `and` / `or` never appear here:
    /// they are lowered to branches. Arithmetic is checked in debug builds.
    Binary {
        dst: LocalId,
        op: BinOp,
        lhs: LocalId,
        rhs: LocalId,
        loc: Span,
    },
    /// `dst = i64(src)`, `f32(src)`, `int(src)` ...: a numeric conversion. `name` is the name used
    /// in the source (it appears in error messages).
    Convert {
        dst: LocalId,
        src: LocalId,
        name: String,
        loc: Span,
    },
    /// A built-in function. `dst` is None when the result is dropped.
    Builtin {
        dst: Option<LocalId>,
        which: Builtin,
        args: Vec<LocalId>,
        loc: Span,
    },
    /// A call of a user function or method (the receiver is the first argument).
    Call {
        dst: Option<LocalId>,
        func: FuncId,
        args: Vec<LocalId>,
        loc: Span,
    },
    /// `dst = list.method(args)` for pop, insert, remove, index, contains, sort, reverse, clear and
    /// extend (std.list). `pop` hands the item's reference to `dst`; `insert` stores its value.
    ListMethod {
        dst: LocalId,
        method: String,
        list: LocalId,
        args: Vec<LocalId>,
        loc: Span,
    },
    /// `dst = dict()` or `set()` (the kind is the type of `dst`).
    NewMap { dst: LocalId },
    /// `dst = map[key]`, E0507 if the key is missing (error span `loc`). A borrowed read.
    MapGet {
        dst: LocalId,
        map: LocalId,
        key: LocalId,
        loc: Span,
    },
    /// `map[key] = value`: stores both (a key that is already there keeps its place).
    MapSet {
        map: LocalId,
        key: LocalId,
        value: LocalId,
    },
    /// `dst = map.method(args)`: get, get_or, contains, remove, keys, values, clear, copy (dict);
    /// add, contains, remove, items, clear, copy (set). Results are new values.
    MapMethod {
        dst: LocalId,
        method: String,
        map: LocalId,
        args: Vec<LocalId>,
    },
    /// A standard-library intrinsic (`__sin`, `__file_read` ...): a call into the C runtime with
    /// primitive and `str` arguments only. The result (if any) is a new value.
    Intrinsic {
        dst: LocalId,
        name: String,
        args: Vec<LocalId>,
    },
    /// `dst = a struct whose fields are the given locals, in declaration order`. `on_stack`: escape
    /// analysis proved no reference outlives the function, so the object lives in a C local.
    NewStruct {
        dst: LocalId,
        fields: Vec<LocalId>,
        on_stack: bool,
    },
    GetField {
        dst: LocalId,
        obj: LocalId,
        field: usize,
    },
    SetField {
        obj: LocalId,
        field: usize,
        value: LocalId,
    },
    /// `dst = [elems...]` (the element type is in the type of `dst`)
    NewList { dst: LocalId, elems: Vec<LocalId> },
    /// `dst = list[index]`, with a bounds check (error span `loc`).
    ListGet {
        dst: LocalId,
        list: LocalId,
        index: LocalId,
        loc: Span,
    },
    /// `list[index] = value`, with a bounds check.
    ListSet {
        list: LocalId,
        index: LocalId,
        value: LocalId,
        loc: Span,
    },
    /// `list.append(value)`
    ListAppend { list: LocalId, value: LocalId },
    /// `dst = a copy of list` (a `for` loop walks over a snapshot, like the prototype).
    ListCopy { dst: LocalId, list: LocalId },
    /// `dst = list[index]` for a loop index that is known to be in range.
    ListGetUnchecked {
        dst: LocalId,
        list: LocalId,
        index: LocalId,
    },
    /// `dst = Variant(payload...)` of the enum type of `dst`.
    NewEnum {
        dst: LocalId,
        variant: usize,
        payload: Vec<LocalId>,
    },
    /// `dst = the variant number of src` (an i64).
    EnumTag { dst: LocalId, src: LocalId },
    /// `dst = payload value number `index` of `src`, known to be variant `variant``.
    EnumPayload {
        dst: LocalId,
        src: LocalId,
        variant: usize,
        index: usize,
    },
    /// `dst = a global constant`
    LoadGlobal { dst: LocalId, id: ConstId },
    /// Store a computed constant (only in the start-up function).
    StoreGlobal { id: ConstId, src: LocalId },
    /// `dst = the function value of `func`` (what `grad(f)` returns; it cannot be called in v0).
    FuncValue { dst: LocalId, func: FuncId },
    /// `dst = (cur < stop)` for a positive step, `(cur > stop)` for a negative one.
    RangeContinues {
        dst: LocalId,
        cur: LocalId,
        stop: LocalId,
        step: LocalId,
    },
    /// `dst = cur + step`, or `stop` if that would overflow (so the loop ends).
    RangeAdvance {
        dst: LocalId,
        cur: LocalId,
        stop: LocalId,
        step: LocalId,
    },
    /// Add a reference to the heap value(s) held by `src` (Atom Economy, docs/memory-model.md).
    Dup { src: LocalId },
    /// Give up the reference held by `src` and set `src` to empty. On an empty local: nothing.
    Drop { src: LocalId },
    /// `dst = src` handing over the reference: `src` is empty afterwards (no count changes).
    Move { dst: LocalId, src: LocalId },
    /// Set `src` to empty without changing a count: its reference was handed over or never owned.
    Forget { src: LocalId },
    /// `dst = dst + rhs` on strings, giving up the old `dst`: appends in place when `dst` is the
    /// only reference to its buffer (P3-M3).
    StrAppend { dst: LocalId, rhs: LocalId },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    Jump(BlockId),
    Branch {
        cond: LocalId,
        then_block: BlockId,
        else_block: BlockId,
    },
    /// Jump by the value of an integer local (an enum tag).
    Switch {
        value: LocalId,
        cases: Vec<(i64, BlockId)>,
        default: BlockId,
    },
    Return(Option<LocalId>),
    /// A run-time error that is always raised when control reaches it.
    Trap {
        code: &'static str,
        title: String,
        label: String,
        loc: Span,
    },
    /// Control cannot get here (after a complete `match`, or the end of a function that returns).
    Unreachable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub term: Term,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    /// The source name for a variable, `""` for a temporary.
    pub name: String,
    pub ty: Type,
    pub is_temp: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    /// `main`, `area`, `Particle.step`
    pub name: String,
    pub params: Vec<LocalId>,
    pub ret: Type,
    pub locals: Vec<Local>,
    pub blocks: Vec<Block>,
    /// Where the function is defined (the error span of a stack overflow in `main`).
    pub span: Span,
    /// The body of a `par for`, outlined (P3-M7): `fn(lo, hi, captured...)` runs the iterations
    /// lo..hi. A call to it means "run lo..hi on the thread pool"; every analysis may read it as
    /// the plain call, because the iterations are independent (the checker's E0415).
    pub par_body: bool,
}

impl Func {
    pub fn ty(&self, local: LocalId) -> &Type {
        &self.locals[local as usize].ty
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<(String, Type)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumDef {
    pub name: String,
    pub variants: Vec<(String, Vec<Type>)>,
}

/// A global constant.
#[derive(Clone, Debug, PartialEq)]
pub struct Global {
    pub name: String,
    pub ty: Type,
    /// A plain literal can be written straight into the C file; anything else is computed by the
    /// start-up function before `main` runs.
    pub literal: Option<Const>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub structs: Vec<StructDef>,
    pub enums: Vec<EnumDef>,
    pub globals: Vec<Global>,
    pub funcs: Vec<Func>,
    /// The function that stores the non-literal constants (runs first), if there are any.
    pub init: Option<FuncId>,
    pub main: FuncId,
}

// ---- the text form (`--dump-sir`) ----

fn local_name(f: &Func, id: LocalId) -> String {
    let l = &f.locals[id as usize];
    if l.name.is_empty() {
        format!("t{id}")
    } else {
        format!("{}#{id}", l.name)
    }
}

fn list(f: &Func, ids: &[LocalId]) -> String {
    ids.iter()
        .map(|i| local_name(f, *i))
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for Const {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Const::Int(v) => write!(out, "{v}"),
            Const::Float(v) => write!(out, "{}", scepter_syntax::pyrepr::repr_float(*v)),
            Const::Bool(b) => write!(out, "{}", if *b { "True" } else { "False" }),
            Const::Str(s) => write!(out, "{}", scepter_syntax::pyrepr::repr_str(s)),
            Const::None => write!(out, "None"),
        }
    }
}

impl Program {
    /// The text form of one instruction, for dumps and test snapshots.
    pub fn inst_text(&self, f: &Func, inst: &Inst) -> String {
        let n = |id: &LocalId| local_name(f, *id);
        let dst_opt =
            |d: &Option<LocalId>| d.map_or(String::new(), |d| format!("{} = ", local_name(f, d)));
        match inst {
            Inst::Const { dst, value } => format!("{} = const {value}", n(dst)),
            Inst::Copy { dst, src } => format!("{} = {}", n(dst), n(src)),
            Inst::Unary { dst, op, src, .. } => format!("{} = {} {}", n(dst), op.symbol(), n(src)),
            Inst::Binary {
                dst, op, lhs, rhs, ..
            } => {
                format!("{} = {} {} {}", n(dst), n(lhs), op.symbol(), n(rhs))
            }
            Inst::Convert { dst, src, name, .. } => format!("{} = {name}({})", n(dst), n(src)),
            Inst::Builtin {
                dst, which, args, ..
            } => {
                format!("{}{}({})", dst_opt(dst), which.name(), list(f, args))
            }
            Inst::Call {
                dst, func, args, ..
            } => format!(
                "{}call {}({})",
                dst_opt(dst),
                self.funcs[*func as usize].name,
                list(f, args)
            ),
            Inst::NewStruct {
                dst,
                fields,
                on_stack,
            } => {
                let ty = f.ty(*dst);
                let at = if *on_stack { " on stack" } else { "" };
                format!("{} = new{at} {ty}({})", n(dst), list(f, fields))
            }
            Inst::GetField { dst, obj, field } => format!("{} = {}.field{field}", n(dst), n(obj)),
            Inst::SetField { obj, field, value } => {
                format!("{}.field{field} = {}", n(obj), n(value))
            }
            Inst::NewList { dst, elems } => format!("{} = list [{}]", n(dst), list(f, elems)),
            Inst::ListGet {
                dst, list, index, ..
            } => {
                format!("{} = {}[{}]", n(dst), n(list), n(index))
            }
            Inst::ListSet {
                list, index, value, ..
            } => {
                format!("{}[{}] = {}", n(list), n(index), n(value))
            }
            Inst::ListAppend { list, value } => format!("{}.append({})", n(list), n(value)),
            Inst::ListCopy { dst, list } => format!("{} = copy {}", n(dst), n(list)),
            Inst::ListGetUnchecked { dst, list, index } => {
                format!("{} = {}[{}] (in range)", n(dst), n(list), n(index))
            }
            Inst::NewEnum {
                dst,
                variant,
                payload,
            } => {
                format!("{} = variant{variant}({})", n(dst), list(f, payload))
            }
            Inst::EnumTag { dst, src } => format!("{} = tag {}", n(dst), n(src)),
            Inst::EnumPayload {
                dst,
                src,
                variant,
                index,
            } => {
                format!("{} = {}.variant{variant}.{index}", n(dst), n(src))
            }
            Inst::LoadGlobal { dst, id } => {
                format!("{} = global {}", n(dst), self.globals[*id as usize].name)
            }
            Inst::StoreGlobal { id, src } => {
                format!("global {} = {}", self.globals[*id as usize].name, n(src))
            }
            Inst::FuncValue { dst, func } => {
                format!("{} = fn {}", n(dst), self.funcs[*func as usize].name)
            }
            Inst::RangeContinues {
                dst,
                cur,
                stop,
                step,
            } => {
                format!(
                    "{} = range_continues({}, {}, {})",
                    n(dst),
                    n(cur),
                    n(stop),
                    n(step)
                )
            }
            Inst::RangeAdvance {
                dst,
                cur,
                stop,
                step,
            } => {
                format!(
                    "{} = range_advance({}, {}, {})",
                    n(dst),
                    n(cur),
                    n(stop),
                    n(step)
                )
            }
            Inst::Dup { src } => format!("dup {}", n(src)),
            Inst::Drop { src } => format!("drop {}", n(src)),
            Inst::Move { dst, src } => format!("{} = move {}", n(dst), n(src)),
            Inst::Forget { src } => format!("forget {}", n(src)),
            Inst::NewMap { dst } => format!("{} = new {}", n(dst), f.ty(*dst)),
            Inst::MapGet { dst, map, key, .. } => format!("{} = {}[{}]", n(dst), n(map), n(key)),
            Inst::MapSet { map, key, value } => format!("{}[{}] = {}", n(map), n(key), n(value)),
            Inst::MapMethod {
                dst,
                method,
                map,
                args,
            } => format!("{} = {}.{method}({})", n(dst), n(map), list(f, args)),
            Inst::ListMethod {
                dst,
                method,
                list: l,
                args,
                ..
            } => format!("{} = {}.{method}({})", n(dst), n(l), list(f, args)),
            Inst::Intrinsic { dst, name, args } => {
                format!("{} = intrinsic {name}({})", n(dst), list(f, args))
            }
            Inst::StrAppend { dst, rhs } => format!("{} = append {}, {}", n(dst), n(dst), n(rhs)),
        }
    }

    pub fn term_text(&self, f: &Func, term: &Term) -> String {
        match term {
            Term::Jump(b) => format!("jump b{b}"),
            Term::Branch {
                cond,
                then_block,
                else_block,
            } => {
                format!(
                    "branch {} ? b{then_block} : b{else_block}",
                    local_name(f, *cond)
                )
            }
            Term::Switch {
                value,
                cases,
                default,
            } => {
                let cs: Vec<String> = cases.iter().map(|(v, b)| format!("{v} => b{b}")).collect();
                format!(
                    "switch {} [{}] else b{default}",
                    local_name(f, *value),
                    cs.join(", ")
                )
            }
            Term::Return(None) => "return".to_string(),
            Term::Return(Some(v)) => format!("return {}", local_name(f, *v)),
            Term::Trap { code, title, .. } => format!("trap {code} {title:?}"),
            Term::Unreachable => "unreachable".to_string(),
        }
    }

    /// The whole program as text: one function after another, one block after another.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for s in &self.structs {
            let fields: Vec<String> = s.fields.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            let _ = writeln!(out, "struct {} {{ {} }}", s.name, fields.join(", "));
        }
        for e in &self.enums {
            let vs: Vec<String> = e
                .variants
                .iter()
                .map(|(n, p)| {
                    let ps: Vec<String> = p.iter().map(ToString::to_string).collect();
                    if ps.is_empty() {
                        n.clone()
                    } else {
                        format!("{n}({})", ps.join(", "))
                    }
                })
                .collect();
            let _ = writeln!(out, "enum {} {{ {} }}", e.name, vs.join(" | "));
        }
        for g in &self.globals {
            match &g.literal {
                Some(c) => {
                    let _ = writeln!(out, "global {}: {} = {c}", g.name, g.ty);
                }
                None => {
                    let _ = writeln!(out, "global {}: {} (set by init)", g.name, g.ty);
                }
            }
        }
        for func in &self.funcs {
            let params: Vec<String> = func
                .params
                .iter()
                .map(|p| format!("{}: {}", local_name(func, *p), func.ty(*p)))
                .collect();
            let _ = writeln!(
                out,
                "\n{}fn {}({}) -> {} {{",
                if func.par_body { "par " } else { "" },
                func.name,
                params.join(", "),
                func.ret
            );
            for (i, b) in func.blocks.iter().enumerate() {
                let _ = writeln!(out, "  b{i}:");
                for inst in &b.insts {
                    let _ = writeln!(out, "    {}", self.inst_text(func, inst));
                }
                let _ = writeln!(out, "    {}", self.term_text(func, &b.term));
            }
            let _ = writeln!(out, "}}");
        }
        out
    }
}
