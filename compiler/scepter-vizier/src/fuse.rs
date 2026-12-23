//! Tensor fusion (docs/vizier.md): a chain of elementwise operations, and the reduction at its end,
//! become one [`Kernel`]: one loop over the data and one new buffer, instead of one of each per
//! operation.
//!
//! An operation is pulled into the one that uses it when that is its only use, both are in the same
//! block, and nothing in between assigns its operands. An operation that is costly (`exp`, `tanh` ...)
//! and surely works on fewer items than its user (it would be repeated for every row) stays on its own.

use std::collections::HashMap;

use scepter_ir::validate::{def, term_uses, uses};
use scepter_ir::{Const, Func, Inst, KOp, Kernel, LocalId, Program, Reduce};
use scepter_sema::{Dim, Prim, Type};

/// The GPU back end binds every tensor of a kernel: Vulkan guarantees room for this many.
const MAX_INPUTS: usize = 7;
const MAX_NODES: usize = 96;

const UNARY: [&str; 13] = [
    "neg",
    "exp",
    "log",
    "sqrt",
    "rsqrt",
    "sin",
    "cos",
    "tanh",
    "abs",
    "floor",
    "erf",
    "gelu",
    "gelu_slope",
];
const BINARY: [&str; 13] = [
    "add", "sub", "mul", "div", "pow", "maximum", "minimum", "lt", "le", "gt", "ge", "eq", "ne",
];
const COSTLY: [&str; 10] = [
    "exp",
    "log",
    "sin",
    "cos",
    "tanh",
    "erf",
    "pow",
    "rsqrt",
    "gelu",
    "gelu_slope",
];

pub(crate) fn dtype(f: &Func, l: LocalId) -> Option<Prim> {
    match f.ty(l) {
        Type::Tensor { dtype, .. } => Some(*dtype),
        _ => None,
    }
}

pub(crate) fn is_elementwise(op: &str) -> bool {
    UNARY.contains(&op) || BINARY.contains(&op) || matches!(op, "where" | "cast" | "scalar")
}

pub fn fuse(program: &mut Program) {
    let mut kernels = std::mem::take(&mut program.kernels);
    for f in &mut program.funcs {
        refine_shapes(f);
        for b in 0..f.blocks.len() {
            fuse_block(f, b, &mut kernels);
        }
    }
    program.kernels = kernels;
}

/// A tensor variable that is assigned once has the shape of what it is assigned.
pub(crate) fn refine_shapes(f: &mut Func) {
    let mut defs = vec![0; f.locals.len()];
    for p in &f.params {
        defs[*p as usize] += 1;
    }
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Some(d) = def(i) {
            defs[d as usize] += 1;
        }
    }
    for b in 0..f.blocks.len() {
        for i in 0..f.blocks[b].insts.len() {
            if let Inst::Copy { dst, src } = f.blocks[b].insts[i]
                && defs[dst as usize] == 1
                && defs[src as usize] == 1
                && dtype(f, dst).is_some()
            {
                f.locals[dst as usize].ty = f.ty(src).clone();
            }
        }
    }
}

/// How often each local is read in the function.
fn reads(f: &Func) -> Vec<usize> {
    let mut n = vec![0; f.locals.len()];
    for b in &f.blocks {
        for u in b.insts.iter().flat_map(uses).chain(term_uses(&b.term)) {
            n[u as usize] += 1;
        }
    }
    n
}

struct Builder<'a> {
    f: &'a Func,
    insts: &'a [Inst],
    reads: &'a [usize],
    /// How many instructions may still be pulled in.
    budget: usize,
    /// Where each local is assigned in this block (only locals assigned once in the function).
    at: &'a HashMap<LocalId, usize>,
    used: Vec<usize>,
    args: Vec<LocalId>,
    scalars: Vec<LocalId>,
    nodes: Vec<(KOp, Prim)>,
    memo: HashMap<LocalId, usize>,
}

impl Builder<'_> {
    fn push(&mut self, op: KOp, p: Prim) -> usize {
        if let Some(k) = self.nodes.iter().position(|n| *n == (op, p)) {
            return k;
        }
        self.nodes.push((op, p));
        self.nodes.len() - 1
    }

    fn input(&mut self, l: LocalId) -> usize {
        let k = self.args.iter().position(|a| *a == l).unwrap_or_else(|| {
            self.args.push(l);
            self.args.len() - 1
        });
        let p = dtype(self.f, l).unwrap_or(Prim::F32);
        self.push(KOp::Input(k), p)
    }

    /// The instruction that made `l`, seen through copies, if it can be moved to position `to`.
    /// Also the positions of the copies on the way.
    /// `count`: how often the user reads `l` (`d * d` is one user).
    fn source(&self, l: LocalId, to: usize, count: usize) -> Option<(usize, Vec<usize>)> {
        let (mut l, mut path, mut count) = (l, Vec::new(), count);
        loop {
            if self.reads[l as usize] != count || self.f.params.contains(&l) {
                return None;
            }
            let i = *self.at.get(&l)?;
            if i >= to {
                return None;
            }
            let inst = &self.insts[i];
            let moved = uses(inst);
            let blocked = self.insts[i + 1..to]
                .iter()
                .any(|x| def(x).is_some_and(|d| moved.contains(&d)));
            if blocked {
                return None;
            }
            match inst {
                Inst::Copy { src, .. } => {
                    path.push(i);
                    l = *src;
                    count = 1;
                }
                Inst::Tensor { op, .. } if is_elementwise(op) => return Some((i, path)),
                _ => return None,
            }
        }
    }

    /// The node for operand `l` of an operation at position `to` on tensors of shape `shape`.
    fn operand(&mut self, l: LocalId, to: usize, count: usize, shape: &Type) -> usize {
        if let Some(k) = self.memo.get(&l) {
            return *k;
        }
        // A number used many times is still a number.
        if let Some(k) = self.number(l) {
            self.memo.insert(l, k);
            return k;
        }
        let room = self.budget > 0 && self.nodes.len() < MAX_NODES;
        if let Some((i, path)) = self.source(l, to, count).filter(|_| room) {
            let Inst::Tensor { op, .. } = &self.insts[i] else {
                return self.input(l);
            };
            let smaller = surely_smaller(self.f.ty(l), shape);
            // `number` did not take this one (an i64 that is not known): its tensor is an input.
            if *op != "scalar" && !(smaller && COSTLY.contains(op)) {
                self.budget -= 1;
                self.used.push(i);
                self.used.extend(path);
                let k = self.compute(i, to, shape);
                self.memo.insert(l, k);
                return k;
            }
        }
        self.input(l)
    }

    /// `l` as a number, when it is a tensor made from one.
    fn number(&mut self, l: LocalId) -> Option<usize> {
        let i = *self.at.get(&l)?;
        let Inst::Tensor {
            op: "scalar", args, ..
        } = &self.insts[i]
        else {
            return None;
        };
        let p = dtype(self.f, l)?;
        let x = args[0];
        let known = self.at.get(&x).map(|j| &self.insts[*j]);
        let value = match known {
            Some(Inst::Const {
                value: Const::Int(v),
                ..
            }) if v.unsigned_abs() < 1 << 53 => Some(*v as f64),
            Some(Inst::Const {
                value: Const::Float(v),
                ..
            }) => Some(*v),
            _ => None,
        };
        if let Some(v) = value {
            return Some(self.push(KOp::Const(v), p));
        }
        // Numbers travel as f64: whole numbers beyond 2^53 would change.
        if p == Prim::I64 || self.scalars.len() == 6 || !self.steady(x, i) {
            return None;
        }
        let k = self
            .scalars
            .iter()
            .position(|s| *s == x)
            .unwrap_or_else(|| {
                self.scalars.push(x);
                self.scalars.len() - 1
            });
        Some(self.push(KOp::Scalar(k), p))
    }

    /// Does `x` keep its value after position `i` of the block?
    fn steady(&self, x: LocalId, i: usize) -> bool {
        !self.insts[i + 1..].iter().any(|d| def(d) == Some(x))
    }

    /// The nodes of the elementwise instruction at `i`, moved to `to`.
    fn compute(&mut self, i: usize, to: usize, shape: &Type) -> usize {
        let Inst::Tensor {
            dst: Some(d),
            op,
            args,
            ..
        } = &self.insts[i]
        else {
            return 0;
        };
        let p = dtype(self.f, *d).unwrap_or(Prim::F32);
        if *op == "scalar" {
            return self.number(*d).unwrap_or_else(|| self.input(*d));
        }
        let count = |a: &LocalId| args.iter().filter(|x| *x == a).count();
        let v: Vec<usize> = args
            .iter()
            .map(|a| self.operand(*a, to, count(a), shape))
            .collect();
        let node = match *op {
            "cast" => KOp::Cast(v[0]),
            "where" => KOp::Select(v[0], v[1], v[2]),
            op if v.len() == 1 => KOp::Unary(op, v[0]),
            op => KOp::Binary(op, v[0], v[1]),
        };
        self.push(node, p)
    }
}

/// Is a tensor of type `a` known to have fewer items than one of type `b` it is combined with?
fn surely_smaller(a: &Type, b: &Type) -> bool {
    let (Type::Tensor { dims: a, .. }, Type::Tensor { dims: b, .. }) = (a, b) else {
        return false;
    };
    let rest = |s: &[Dim]| s.iter().any(|d| matches!(d, Dim::Rest(_)));
    if rest(a) || rest(b) {
        return a.is_empty() && !b.is_empty();
    }
    let small = |(x, y): (&Dim, &Dim)| *x == Dim::Size(1) && *y != Dim::Size(1);
    a.len() < b.len() || a.iter().zip(b).any(small)
}

fn fuse_block(f: &mut Func, b: usize, kernels: &mut Vec<Kernel>) {
    let is_tensor_op = |i: &Inst| matches!(i, Inst::Tensor { dst: Some(_), op, .. } if is_elementwise(op) || reduction(op));
    if !f.blocks[b].insts.iter().any(is_tensor_op) {
        return;
    }
    let mut defs = vec![0; f.locals.len()];
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Some(d) = def(i) {
            defs[d as usize] += 1;
        }
    }
    let reads = reads(f);
    let insts = f.blocks[b].insts.clone();
    let at: HashMap<LocalId, usize> = insts
        .iter()
        .enumerate()
        .filter_map(|(i, x)| def(x).map(|d| (d, i)))
        .filter(|(d, _)| defs[*d as usize] == 1)
        .collect();
    let mut out: Vec<Option<Inst>> = insts.iter().cloned().map(Some).collect();
    // From the last to the first: the end of a chain takes in as much as it can.
    for i in (0..insts.len()).rev() {
        let Some(Inst::Tensor {
            dst: Some(d),
            op,
            args,
            ints,
            loc,
        }) = out[i].clone()
        else {
            continue;
        };
        let reduce = reduction(op).then(|| Reduce {
            op,
            keep: ints[0] != 0,
            axis: ints.get(1).copied(),
        });
        if !is_elementwise(op) && reduce.is_none() || op == "scalar" {
            continue;
        }
        if reduce.is_some() && dtype(f, args[0]).is_none_or(|p| !p.is_float()) {
            continue; // whole numbers are added by the reference code
        }
        // A chain with too many inputs is cut: try again with fewer operations.
        let attempt = |budget: usize| {
            let mut k = Builder {
                f,
                insts: &insts,
                reads: &reads,
                budget,
                at: &at,
                used: vec![],
                args: vec![],
                scalars: vec![],
                nodes: vec![],
                memo: HashMap::new(),
            };
            let root = if reduce.is_some() {
                k.operand(args[0], i, 1, f.ty(args[0]))
            } else {
                k.compute(i, i, f.ty(d))
            };
            (k, root)
        };
        let (mut k, root) = [64, 16, 8, 4, 2, 1]
            .into_iter()
            .map(attempt)
            .find(|(k, _)| k.args.len() <= MAX_INPUTS)
            .unwrap_or_else(|| attempt(0));
        // The result is the last node; operands that were seen before can sit after it.
        if root + 1 != k.nodes.len() {
            let n = k.nodes[root];
            k.nodes.push(n);
        }
        if k.args.is_empty() {
            continue; // only numbers: the reference code does it
        }
        let kernel = Kernel {
            inputs: k.args.iter().filter_map(|a| dtype(f, *a)).collect(),
            scalars: k.scalars.len(),
            nodes: k.nodes,
        };
        let (args, scalars, used) = (k.args, k.scalars, k.used);
        let id = kernels
            .iter()
            .position(|x| *x == kernel)
            .unwrap_or_else(|| {
                kernels.push(kernel);
                kernels.len() - 1
            });
        for u in used {
            out[u] = None;
        }
        out[i] = Some(Inst::Kernel {
            dst: d,
            kernel: id as u32,
            args,
            scalars,
            reduce,
            reuse: 0,
            loc,
        });
    }
    f.blocks[b].insts = out.into_iter().flatten().collect();
    // Numbers that went into kernels: their tensors are not needed any more.
    loop {
        let reads = self::reads(f);
        let before = f.blocks[b].insts.len();
        f.blocks[b].insts.retain(|i| {
            !matches!(i, Inst::Tensor { dst: Some(d), op: "scalar", .. } if reads[*d as usize] == 0)
        });
        if f.blocks[b].insts.len() == before {
            break;
        }
    }
}

fn reduction(op: &str) -> bool {
    matches!(op, "sum" | "mean" | "max" | "min")
}
