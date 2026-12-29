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

use scepter_sema::{Prim, Type};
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
    /// No value at all: what a local has before anything is in it. Nobody may look at it (lower/tries.rs).
    Empty,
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
    /// SIMD vectors (DQ-37): load(list, index), store(list, index, v), fill(x), sum(v),
    /// item(v, index). Arithmetic on two vectors is `Binary`.
    Vec {
        dst: Option<LocalId>,
        op: &'static str,
        args: Vec<LocalId>,
        loc: Span,
    },
    /// A tensor primitive (docs/tensors.md): `op` is its name, `ints` what is fixed at compile time
    /// (axes, flags). The result is a new value; its operands are only looked at.
    Tensor {
        dst: Option<LocalId>,
        op: &'static str,
        args: Vec<LocalId>,
        ints: Vec<i64>,
        loc: Span,
    },
    /// `dst = op(dst, args...)` giving up the old `dst`, whose buffer is written in place when nobody
    /// else holds it. `set`: `dst[args[0]] = args[1]`; `accumulate`: `dst + args[0]`, where an empty
    /// `dst` counts as zero; `add_slice`, `add_item`: `args[0]` added where a slice or item of a tensor
    /// like `args[1]` was taken, from position `args[2]` of dimension `axis`.
    TensorUpdate {
        dst: LocalId,
        op: &'static str,
        args: Vec<LocalId>,
        axis: i64,
        loc: Span,
    },
    /// A fused elementwise computation (`Program::kernels`), with a reduction of its result if
    /// `reduce` is set. `scalars` are numbers, `args` tensors. Bit k of `reuse`: `args[k]` is dead
    /// afterwards, so its buffer may become the result's.
    Kernel {
        dst: LocalId,
        kernel: u32,
        args: Vec<LocalId>,
        scalars: Vec<LocalId>,
        reduce: Option<Reduce>,
        reuse: u32,
        loc: Span,
    },
    /// A standard-library intrinsic (`__sin`, `__file_read` ...): a call into the C runtime with
    /// primitive and `str` arguments only. The result (if any) is a new value.
    Intrinsic {
        dst: LocalId,
        name: String,
        args: Vec<LocalId>,
    },
    /// Something with objects of Python: `op` is a function of runtime/python/ (lower/python.rs has all of them). The result is a
    /// new value; the arguments are only looked at. `func`: for `func`, the function that Python can call.
    Py {
        dst: LocalId,
        op: &'static str,
        args: Vec<LocalId>,
        func: Option<FuncId>,
        loc: Span,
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
    /// `dst = list[index]` for an index that is known to be in range. `buffer`: the number of the
    /// buffer in a fast loop (`Func::fast_loops`).
    ListGetUnchecked {
        dst: LocalId,
        list: LocalId,
        index: LocalId,
        buffer: Option<u32>,
    },
    /// `list[index] = value` for a number, known to be in range (a fast loop, `loops.rs`).
    ListSetUnchecked {
        list: LocalId,
        index: LocalId,
        value: LocalId,
        buffer: u32,
    },
    /// `dst =` every access is in range for the whole loop `cur..stop`, and the buffers of each pair
    /// belong to different lists (`loops.rs`).
    LoopGuard {
        dst: LocalId,
        cur: LocalId,
        stop: LocalId,
        accesses: Vec<Access>,
        distinct: Vec<(Buffer, Buffer)>,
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
    /// `dst = lhs op rhs` on whole numbers without a check (scepter_vizier::overflow): it is known to fit, or `Suspect` watches it.
    /// `small`: a product whose marks say that both numbers have half of the bits at most, or that nobody looks at.
    Wrapping {
        dst: LocalId,
        op: BinOp,
        lhs: LocalId,
        rhs: LocalId,
        small: bool,
    },
    /// Set bits in `marks` if `lhs op rhs` may not fit. Never the other way round: without a mark it fits.
    Suspect {
        marks: LocalId,
        how: Suspicion,
        lhs: LocalId,
        rhs: LocalId,
    },
    /// `dst =` the numbers of `all` fit into an i64 for every value `cur..stop` of the loop variable.
    IndexFits {
        dst: LocalId,
        cur: LocalId,
        stop: LocalId,
        all: Vec<Ix>,
    },
    /// `dst =` where the next piece of the loop ends: at `cur + most`, or at `stop`. `cur < stop` holds.
    PieceEnd {
        dst: LocalId,
        cur: LocalId,
        stop: LocalId,
        most: i64,
    },
    /// `dst =` `start` and `to - from` numbers, none larger than `sizes` says, have a sum that fits, also on the way. `down`: they are
    /// subtracted.
    SumFits {
        dst: LocalId,
        start: LocalId,
        sizes: LocalId,
        from: LocalId,
        to: LocalId,
        down: bool,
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

/// How `Inst::Suspect` looks at two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suspicion {
    /// The sign of the marks: the sum does not fit.
    Add,
    /// The sign of the marks: the difference does not fit.
    Sub,
    /// Any bit: the product does not fit; for 64 bits already if one of the numbers does not fit into 32.
    Mul,
    /// The bits of `lhs` without its sign, for `SumFits`.
    Size,
}

/// The reduction at the end of a kernel, over one dimension or (None) all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reduce {
    pub op: &'static str,
    pub keep: bool,
    pub axis: Option<i64>,
}

/// One step of a kernel, on the results of earlier steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KOp {
    /// Item i of a tensor argument.
    Input(usize),
    /// A number argument.
    Scalar(usize),
    Const(f64),
    Unary(&'static str, usize),
    Binary(&'static str, usize, usize),
    /// `if a != 0 { b } else { c }`
    Select(usize, usize, usize),
    Cast(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kernel {
    pub inputs: Vec<Prim>,
    pub scalars: usize,
    /// The last node is the result.
    pub nodes: Vec<(KOp, Prim)>,
}

impl Kernel {
    pub fn out(&self) -> Prim {
        self.nodes.last().map_or(Prim::F32, |n| n.1)
    }

    /// The number of operations (not inputs or constants).
    pub fn ops(&self) -> usize {
        let is_op = |o: &KOp| !matches!(o, KOp::Input(_) | KOp::Scalar(_) | KOp::Const(_));
        self.nodes.iter().filter(|(o, _)| is_op(o)).count()
    }

    /// `(a + b).exp()`, for reports.
    pub fn text(&self) -> String {
        let mut t: Vec<String> = Vec::new();
        for (op, ty) in &self.nodes {
            t.push(match op {
                KOp::Input(i) => format!("{}", (b'a' + (*i as u8) % 26) as char),
                KOp::Scalar(i) => format!("s{i}"),
                KOp::Const(v) => format!("{v}"),
                KOp::Unary(f, x) => format!("{f}({})", t[*x]),
                KOp::Binary(f, x, y) => format!("{f}({}, {})", t[*x], t[*y]),
                KOp::Select(c, x, y) => format!("where({}, {}, {})", t[*c], t[*x], t[*y]),
                KOp::Cast(x) => format!("{}({})", ty.name(), t[*x]),
            });
        }
        t.pop().unwrap_or_default()
    }
}

/// An index that is affine in the variable of a loop (`loops.rs`). `Local`s keep their value during
/// the loop.
#[derive(Clone, Debug, PartialEq)]
pub enum Ix {
    Var,
    Local(LocalId),
    Const(i64),
    Add(Box<Ix>, Box<Ix>),
    Sub(Box<Ix>, Box<Ix>),
    Mul(Box<Ix>, Box<Ix>),
}

impl Ix {
    pub fn has_var(&self) -> bool {
        match self {
            Ix::Var => true,
            Ix::Local(_) | Ix::Const(_) => false,
            Ix::Add(a, b) | Ix::Sub(a, b) | Ix::Mul(a, b) => a.has_var() || b.has_var(),
        }
    }

    pub fn is_leaf(&self) -> bool {
        matches!(self, Ix::Var | Ix::Local(_) | Ix::Const(_))
    }

    pub fn locals(&self) -> Vec<LocalId> {
        match self {
            Ix::Local(l) => vec![*l],
            Ix::Var | Ix::Const(_) => vec![],
            Ix::Add(a, b) | Ix::Sub(a, b) | Ix::Mul(a, b) => [a.locals(), b.locals()].concat(),
        }
    }
}

/// `list[index]`, or `list[row][index]`, in a loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub list: LocalId,
    pub row: Option<Ix>,
    pub index: Ix,
}

/// The item buffer of `list` (or of `list[row]`), which stays the same during the loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Buffer {
    pub list: LocalId,
    pub row: Option<Ix>,
    pub elem: Type,
    pub written: bool,
}

/// The copy of a loop that runs without bounds checks after its `LoopGuard`. No written buffer
/// overlaps another buffer of the loop, or anything that is not a buffer: that is the proof behind
/// every `restrict` and `noalias` the back ends write.
#[derive(Clone, Debug, PartialEq)]
pub struct FastLoop {
    /// The header first.
    pub blocks: Vec<BlockId>,
    /// `buffers[k]` has number `first_buffer + k`.
    pub first_buffer: u32,
    pub buffers: Vec<Buffer>,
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
    /// The counter of this block (`Program::counted`). Copies of a block, from inlining for example, have the same one.
    pub origin: Option<u32>,
}

/// A function whose blocks have counters, as a profile knows it: with the same name and hash it is the same code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub name: String,
    pub hash: u64,
    pub blocks: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    /// The source name for a variable, `""` for a temporary.
    pub name: String,
    pub ty: Type,
    pub is_temp: bool,
}

/// The name of the variable with what a `with` has to close. It is needed until then, whatever the instructions say.
pub const OPEN: &str = " with";

/// What a call of an outlined body (`par_body`) does with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Runs {
    /// The iterations of a `par for`, on all threads.
    #[default]
    Loop,
    /// Once and here, and an error in it comes back (lower/exports.rs).
    Guarded,
    /// Not now: when an error ends the program, unless `__with_pop` comes first (lower/with.rs).
    Later,
    /// Many times, with other values: a property test (lower/tests.rs).
    Tested,
}

impl Runs {
    /// The function of the runtime that does it.
    pub fn with(self) -> &'static str {
        match self {
            Runs::Loop => "sct_par_for",
            Runs::Guarded => "sct_py_run",
            Runs::Later => "sct_with_push",
            Runs::Tested => "sct_test_run",
        }
    }
}

/// Something that Python sees of a module (`@export`).
#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    pub kind: ExportKind,
    /// The struct that it belongs to, or "".
    pub owner: String,
    pub name: String,
    /// `self` is one of them.
    pub params: Vec<ExportParam>,
    /// The type of the result, for people.
    pub ret: String,
    pub doc: String,
    /// `fn(arguments: py) -> py`
    pub func: FuncId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Function,
    /// Builds a struct.
    New,
    Get,
    Set,
    Method,
    /// `repr(p)`
    Show,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportParam {
    pub name: String,
    /// For people
    pub ty: String,
    pub optional: bool,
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
    /// How a function that is built like the body of a `par for` runs.
    pub runs: Runs,
    pub fast_loops: Vec<FastLoop>,
    /// `grad(f)(...)`: this function has no body yet; Vizier writes it from the body of `f`.
    pub grad_of: Option<GradOf>,
}

/// A request for a derivative (docs/grad.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GradOf {
    pub func: FuncId,
    /// The parameters to differentiate for.
    pub wrt: Vec<usize>,
    /// Return a record with the value and the gradients, not one gradient.
    pub record: bool,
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
    /// A variable at the top level of the program: `main` stores into it, and functions read it.
    pub variable: bool,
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
    /// A module for Python has no `main` that runs, but these.
    pub exports: Option<Vec<Export>>,
    /// `main` are statements at the top level: a module runs them when it is imported.
    pub runs: bool,
    pub kernels: Vec<Kernel>,
    /// The functions whose blocks have counters; the first block of the first one has number 0 (scepter_vizier::profile).
    pub counted: Vec<Counted>,
    /// How often every counter was reached in a run of the program; empty: nobody measured that.
    pub profile: Vec<u64>,
}

impl Program {
    /// How many counters there are.
    pub fn counters(&self) -> u32 {
        self.counted.iter().map(|c| c.blocks).sum()
    }

    /// How often this block ran, if that was measured.
    pub fn count(&self, block: &Block) -> Option<u64> {
        self.profile.get(block.origin? as usize).copied()
    }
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
            Const::Empty => write!(out, "(empty)"),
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
            Inst::Vec { dst, op, args, .. } => {
                format!("{}vec {op}({})", dst_opt(dst), list(f, args))
            }
            Inst::Tensor {
                dst,
                op,
                args,
                ints,
                ..
            } => {
                let ints: Vec<String> = ints.iter().map(ToString::to_string).collect();
                let ints = match ints.is_empty() {
                    true => String::new(),
                    false => format!(" [{}]", ints.join(", ")),
                };
                format!("{}tensor {op}({}){ints}", dst_opt(dst), list(f, args))
            }
            Inst::TensorUpdate { dst, op, args, .. } => {
                format!("{} = tensor {op} in place({})", n(dst), list(f, args))
            }
            Inst::Kernel {
                dst,
                kernel,
                args,
                scalars,
                reduce,
                ..
            } => {
                let k = &self.kernels[*kernel as usize];
                let r = reduce.map_or(String::new(), |r| match r.axis {
                    Some(a) => format!(" then {}({a})", r.op),
                    None => format!(" then {}()", r.op),
                });
                let args = [args.clone(), scalars.clone()].concat();
                format!("{} = kernel [{}]({}){r}", n(dst), k.text(), list(f, &args))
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
            Inst::ListSetUnchecked {
                list, index, value, ..
            } => format!("{}[{}] = {} (in range)", n(list), n(index), n(value)),
            Inst::LoopGuard {
                dst,
                accesses,
                distinct,
                ..
            } => format!(
                "{} = guard: {} accesses in range, {} buffer pairs distinct",
                n(dst),
                accesses.len(),
                distinct.len()
            ),
            Inst::ListGetUnchecked {
                dst, list, index, ..
            } => {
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
            Inst::Wrapping {
                dst, op, lhs, rhs, ..
            } => format!(
                "{} = {} {} {} (unchecked)",
                n(dst),
                n(lhs),
                op.symbol(),
                n(rhs)
            ),
            Inst::Suspect {
                marks,
                how,
                lhs,
                rhs,
            } => format!("{} |= suspect {how:?}({}, {})", n(marks), n(lhs), n(rhs)),
            Inst::IndexFits { dst, all, .. } => {
                format!("{} = {} numbers fit for the whole loop", n(dst), all.len())
            }
            Inst::PieceEnd {
                dst,
                cur,
                stop,
                most,
            } => format!("{} = min({} + {most}, {})", n(dst), n(cur), n(stop)),
            Inst::SumFits {
                dst, start, sizes, ..
            } => format!(
                "{} = the sum from {} with sizes {} fits",
                n(dst),
                n(start),
                n(sizes)
            ),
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
            Inst::Py { dst, op, args, .. } => format!("{} = py {op}({})", n(dst), list(f, args)),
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
