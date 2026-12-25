//! Tensor shapes at compile time (DQ-51 to DQ-53, docs/tensors.md): broadcasting, matrix products,
//! solving the dimension variables of a call, and the shape rule of every tensor primitive.
//!
//! A shape is a list of [`Dim`]s. The rules never guess: where a size is `?`, the result is `?` and the
//! program checks at run time; where two known sizes disagree, the rule returns a [`ShapeError`].

use std::collections::HashMap;

use crate::types::{BOOL, Dim, F32, I64, NONE, Prim, STR, Type};

/// A diagnostic without its position.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeError {
    pub code: &'static str,
    pub title: String,
    pub label: String,
    pub help: String,
}

type Shape = Vec<Dim>;
type Res<T> = Result<T, ShapeError>;

fn err<T>(code: &'static str, title: &str, label: String, help: impl Into<String>) -> Res<T> {
    Err(ShapeError {
        code,
        title: title.to_string(),
        label,
        help: help.into(),
    })
}

/// The shape of a tensor about which nothing is known, not even how many dimensions it has.
pub fn unknown() -> Shape {
    vec![Dim::Rest("?".to_string())]
}

fn is_unknown(s: &[Dim]) -> bool {
    matches!(s, [Dim::Rest(n)] if n == "?")
}

fn has_rest(s: &[Dim]) -> bool {
    s.iter().any(|d| matches!(d, Dim::Rest(_)))
}

pub fn show(s: &[Dim]) -> String {
    let parts: Vec<String> = s.iter().map(ToString::to_string).collect();
    format!("[{}]", parts.join(", "))
}

/// Two shapes under each other, aligned at the last dimension.
fn aligned(a: &[Dim], b: &[Dim]) -> String {
    format!("{} and {}", show(a), show(b))
}

/// Can a tensor of shape `have` be used where `want` is needed?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Yes,
    /// Only if the sizes turn out right: the program checks them.
    AtRunTime,
    No,
}

pub fn fits(have: &[Dim], want: &[Dim]) -> Fit {
    if have == want || is_unknown(want) {
        return Fit::Yes;
    }
    if is_unknown(have) {
        return Fit::AtRunTime;
    }
    // `*S` in a type fits only itself, at the same place.
    let split = |s: &[Dim]| s.iter().position(|d| matches!(d, Dim::Rest(_)));
    match (split(have), split(want)) {
        (None, None) if have.len() == want.len() => {}
        (Some(i), Some(j)) if i == j && have.len() == want.len() => {}
        _ => return Fit::No,
    }
    let mut fit = Fit::Yes;
    for (h, w) in have.iter().zip(want) {
        match (h, w) {
            _ if h == w => {}
            (_, Dim::Dyn) => {}
            (Dim::Dyn, _) => fit = Fit::AtRunTime,
            _ => return Fit::No,
        }
    }
    fit
}

/// The shape of a value that has shape `a` on one path of the program and `b` on another.
pub fn join(a: &[Dim], b: &[Dim]) -> Shape {
    if a == b {
        return a.to_vec();
    }
    if a.len() != b.len() || has_rest(a) || has_rest(b) {
        return unknown();
    }
    let pick = |(x, y): (&Dim, &Dim)| if x == y { x.clone() } else { Dim::Dyn };
    a.iter().zip(b).map(pick).collect()
}

/// The shape of an elementwise operation on `a` and `b` (NumPy and PyTorch rules).
pub fn broadcast(a: &[Dim], b: &[Dim]) -> Res<Shape> {
    if a == b || b.is_empty() {
        return Ok(a.to_vec());
    }
    if a.is_empty() {
        return Ok(b.to_vec());
    }
    if is_unknown(a) || is_unknown(b) {
        return Ok(unknown());
    }
    let rest = |s: &[Dim]| s.iter().position(|d| matches!(d, Dim::Rest(_)));
    if let (Some(i), Some(j)) = (rest(a), rest(b))
        && a[..=i] == b[..=j]
        && a.len() == b.len()
    {
        // `[*S, N]` with `[*S, 1]`
        let tail = broadcast(&a[i + 1..], &b[i + 1..])?;
        return Ok([a[..=i].to_vec(), tail].concat());
    }
    if has_rest(a) || has_rest(b) {
        // `[*S, N]` with `[N]` or `[1]`: decided by the dimensions after `*S`.
        let (long, short) = if has_rest(a) { (a, b) } else { (b, a) };
        let after = long
            .iter()
            .rev()
            .take_while(|d| !matches!(d, Dim::Rest(_)))
            .count();
        if !has_rest(short) && short.len() <= after {
            let tail = broadcast(&long[long.len() - after..], short)?;
            let mut out = long[..long.len() - after].to_vec();
            out.extend(tail);
            return Ok(out);
        }
        return err(
            "E0417",
            "tensor shapes do not fit",
            aligned(a, b),
            "nothing is known about the sizes inside `*...`, so only the same shape or trailing \
             dimensions can be combined with it",
        );
    }
    let n = a.len().max(b.len());
    let at = |s: &[Dim], i: usize| {
        let missing = n - s.len();
        if i < missing {
            Dim::Size(1)
        } else {
            s[i - missing].clone()
        }
    };
    let mut out = Vec::with_capacity(n);
    for i in (0..n).rev() {
        out.push(match (at(a, i), at(b, i)) {
            (x, y) if x == y => x,
            (Dim::Size(1), y) => y,
            (x, Dim::Size(1)) => x,
            // `?` may turn out to be 1, or to be the other size.
            (Dim::Dyn, Dim::Size(k)) | (Dim::Size(k), Dim::Dyn) => Dim::Size(k),
            (Dim::Dyn, _) | (_, Dim::Dyn) => Dim::Dyn,
            (x, y) => {
                return err(
                    "E0417",
                    "tensor shapes do not fit",
                    aligned(a, b),
                    format!(
                        "aligned at the last dimension, {x} meets {y}: sizes must be equal, or one \
                         of them 1"
                    ),
                );
            }
        });
    }
    out.reverse();
    Ok(out)
}

/// The shape of `a @ b`.
pub fn matmul(a: &[Dim], b: &[Dim]) -> Res<Shape> {
    if is_unknown(a) || is_unknown(b) {
        return Ok(unknown());
    }
    let inner = |s: &[Dim], from_end: usize| {
        s.len()
            .checked_sub(from_end)
            .map(|i| s[i].clone())
            .filter(|d| !matches!(d, Dim::Rest(_)))
    };
    let help = "`@` needs A[..., M, K] @ B[..., K, N]; a vector counts as one row on the left and one \
                column on the right";
    let (Some(k1), Some(k2)) = (inner(a, 1), inner(b, if b.len() == 1 { 1 } else { 2 })) else {
        return err(
            "E0418",
            "`@` needs tensors with dimensions",
            aligned(a, b),
            help,
        );
    };
    if k1 != k2 && k1 != Dim::Dyn && k2 != Dim::Dyn {
        return err(
            "E0417",
            "tensor shapes do not fit for `@`",
            format!("{} @ {}", show(a), show(b)),
            format!("matmul needs A[..., M, K] @ B[..., K, N]; got K={k1} vs {k2}"),
        );
    }
    let batch = |s: &[Dim]| s[..s.len().saturating_sub(2)].to_vec();
    let mut out = broadcast(&batch(a), &batch(b))?;
    if a.len() >= 2 {
        match inner(a, 2) {
            Some(m) => out.push(m),
            None => return Ok(unknown()),
        }
    }
    if b.len() >= 2 {
        out.push(b[b.len() - 1].clone());
    }
    Ok(out)
}

/// Finds the dimension variables of a called function from the arguments.
#[derive(Default)]
pub struct Solver {
    dims: HashMap<String, Dim>,
    rests: HashMap<String, Shape>,
}

impl Solver {
    /// Make the parameter shape `param` equal to the argument shape `arg`.
    pub fn unify(&mut self, param: &[Dim], arg: &[Dim]) -> Res<()> {
        if is_unknown(param) || is_unknown(arg) {
            return Ok(()); // checked at run time, when the function starts
        }
        let wrong_rank = || {
            err(
                "E0418",
                "wrong number of dimensions",
                format!("found {}", show(arg)),
                format!("this parameter is {}", show(param)),
            )
        };
        let (head, rest, tail) = match param.iter().position(|d| matches!(d, Dim::Rest(_))) {
            Some(i) => (&param[..i], Some(&param[i]), &param[i + 1..]),
            None => (param, None, &param[param.len()..]),
        };
        if arg.len() < head.len() + tail.len() || rest.is_none() && arg.len() != head.len() {
            return wrong_rank();
        }
        for (p, a) in head.iter().zip(arg) {
            self.one(p, a, param, arg)?;
        }
        for (p, a) in tail.iter().rev().zip(arg.iter().rev()) {
            self.one(p, a, param, arg)?;
        }
        if let Some(Dim::Rest(name)) = rest {
            let middle = arg[head.len()..arg.len() - tail.len()].to_vec();
            match self.rests.get(name) {
                None => {
                    self.rests.insert(name.clone(), middle);
                }
                Some(known) => match fits(&middle, known) {
                    Fit::No => {
                        return err(
                            "E0417",
                            "tensor shapes do not fit",
                            format!("found {}", show(arg)),
                            format!("`*{name}` is {} in an earlier argument", show(known)),
                        );
                    }
                    _ => {
                        let joined = refine(known, &middle);
                        self.rests.insert(name.clone(), joined);
                    }
                },
            }
        }
        Ok(())
    }

    fn one(&mut self, p: &Dim, a: &Dim, param: &[Dim], arg: &[Dim]) -> Res<()> {
        let clash = |want: &Dim, why: String| {
            err(
                "E0417",
                "tensor shapes do not fit",
                format!("found {}, needed {}", show(arg), show(param)),
                format!("got {a} where {want} is needed{why}"),
            )
        };
        match (p, a) {
            (Dim::Dyn, _) | (_, Dim::Dyn) => Ok(()),
            (_, Dim::Rest(_)) => err(
                "E0418",
                "wrong number of dimensions",
                format!("found {}", show(arg)),
                format!("this parameter is {}", show(param)),
            ),
            (Dim::Name(n), _) => match self.dims.get(n) {
                None => {
                    self.dims.insert(n.clone(), a.clone());
                    Ok(())
                }
                Some(known) if known == a => Ok(()),
                Some(known) => clash(known, format!(": `{n}` is {known} in an earlier argument")),
            },
            _ if p == a => Ok(()),
            _ => clash(p, String::new()),
        }
    }

    /// The caller's view of a shape of the called function.
    pub fn apply(&self, s: &[Dim]) -> Shape {
        let mut out = Vec::new();
        for d in s {
            match d {
                Dim::Name(n) => out.push(self.dims.get(n).cloned().unwrap_or(Dim::Dyn)),
                Dim::Rest(n) => match self.rests.get(n) {
                    Some(r) => out.extend(r.iter().cloned()),
                    None => return unknown(),
                },
                _ => out.push(d.clone()),
            }
        }
        if out.iter().filter(|d| matches!(d, Dim::Rest(_))).count() > 1 {
            return unknown();
        }
        out
    }

    pub fn apply_type(&self, t: &Type) -> Type {
        map_dims(t, &|s| self.apply(s))
    }
}

/// `a` and `b` describe the same tensor: keep what either knows.
fn refine(a: &[Dim], b: &[Dim]) -> Shape {
    let pick = |(x, y): (&Dim, &Dim)| if *x == Dim::Dyn { y.clone() } else { x.clone() };
    a.iter().zip(b).map(pick).collect()
}

/// `t` with `f` applied to the shape of every tensor type inside.
pub fn map_dims(t: &Type, f: &dyn Fn(&[Dim]) -> Shape) -> Type {
    let go = |t: &Type| Box::new(map_dims(t, f));
    match t {
        Type::Tensor { dtype, dims } => Type::Tensor {
            dtype: *dtype,
            dims: f(dims),
        },
        Type::List(e) => Type::List(go(e)),
        Type::Option(e) => Type::Option(go(e)),
        Type::Set(e) => Type::Set(go(e)),
        Type::Result(a, b) => Type::Result(go(a), go(b)),
        Type::Dict(k, v) => Type::Dict(go(k), go(v)),
        _ => t.clone(),
    }
}

/// Do two types differ at most in the shapes of tensors inside them, in a way that may fit?
pub fn compatible(have: &Type, want: &Type) -> Fit {
    let two = |a: Fit, b: Fit| match (a, b) {
        (Fit::No, _) | (_, Fit::No) => Fit::No,
        (Fit::Yes, Fit::Yes) => Fit::Yes,
        _ => Fit::AtRunTime,
    };
    match (have, want) {
        (Type::Tensor { dtype: a, dims: x }, Type::Tensor { dtype: b, dims: y }) if a == b => {
            fits(x, y)
        }
        (Type::List(a), Type::List(b)) | (Type::Option(a), Type::Option(b)) => compatible(a, b),
        (Type::Dict(k, a), Type::Dict(l, b)) if k == l => compatible(a, b),
        (Type::Result(a, b), Type::Result(c, d)) => two(compatible(a, c), compatible(b, d)),
        _ if have == want => Fit::Yes,
        _ => Fit::No,
    }
}

// ---- primitives ----

/// An argument of a primitive, as the checker saw it.
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<String>,
    pub ty: Type,
    /// The value of an integer or bool literal.
    pub literal: Option<i64>,
    /// The size this integer is known to be (a literal, or a dimension variable used as a number).
    pub dim: Dim,
}

/// A resolved call of a primitive: which arguments it takes at run time (by position in the call), the
/// integers that are fixed at compile time (axes, flags), and the type of the result.
#[derive(Clone, Debug, PartialEq)]
pub struct OpCall {
    pub op: &'static str,
    pub args: Vec<usize>,
    pub ints: Vec<i64>,
    pub result: Type,
}

/// Elementwise functions of one float tensor.
pub const UNARY: [&str; 11] = [
    "exp", "log", "sqrt", "rsqrt", "sin", "cos", "tanh", "abs", "floor", "erf", "neg",
];
/// Elementwise functions of two tensors, besides the operators.
pub const BINARY: [&str; 3] = ["maximum", "minimum", "pow"];
/// Every primitive, for `orb.name` and for suggestions.
pub const NAMES: [&str; 54] = [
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
    "neg",
    "maximum",
    "minimum",
    "pow",
    "where",
    "sum",
    "mean",
    "max",
    "min",
    "argmax",
    "top",
    "matmul",
    "reshape",
    "permute",
    "transpose",
    "expand",
    "unsqueeze",
    "squeeze",
    "flatten",
    "slice",
    "select",
    "concat",
    "stack",
    "gather",
    "scatter_add",
    "take",
    "to_f32",
    "to_f64",
    "to_i32",
    "to_i64",
    "zeros",
    "ones",
    "full",
    "zeros_like",
    "ones_like",
    "arange",
    "rand",
    "randn",
    "tensor",
    "item",
    "size",
    "ndim",
    "numel",
    "format",
];
/// Primitives that make a tensor from numbers: only `orb.name(...)`, never `x.name(...)`.
const CREATE: [&str; 8] = [
    "zeros", "ones", "full", "arange", "rand", "randn", "tensor", "concat",
];

/// What `orb` itself is written with: several operations of a transformer in one pass (docs/vizier.md).
const FUSED: [&str; 14] = [
    "_gelu",
    "_linear",
    "_layer_norm",
    "_attention",
    "_attend",
    "_turn",
    "_project",
    "_project_normed",
    "_project_gated",
    "_rows",
    "_experts",
    "_silent",
    "_turned",
    "_neurons",
];

/// What `orb.io` reads files with (runtime/tensor/sct_map.c).
const FILES: [&str; 6] = [
    "_map",
    "_view",
    "_int_at",
    "_float_at",
    "_text_at",
    "_touch",
];
/// The operations that take a packed tensor.
const PACKED: [&str; 12] = [
    "to_f32",
    "size",
    "ndim",
    "numel",
    "format",
    "_project",
    "_rows",
    "_project_normed",
    "_project_gated",
    "_experts",
    "_silent",
    "_turned",
];

pub fn is_packed(t: &Type) -> bool {
    match t {
        Type::Tensor { dtype, .. } => *dtype == Prim::Packed,
        Type::List(e) => is_packed(e),
        _ => false,
    }
}

pub fn packed_error(t: &Type) -> ShapeError {
    ShapeError {
        code: "E0419",
        title: "a packed tensor cannot be used here".to_string(),
        label: format!("found {t}"),
        help: "its numbers are stored as in the file; convert it with .to_f32()".to_string(),
    }
}

pub fn is_primitive(name: &str) -> bool {
    NAMES.contains(&name)
        || FILES.contains(&name)
        || matches!(
            name,
            "tolist"
                | "detach"
                | "to"
                | "device"
                | "device_of"
                | "memory"
                | "rand_like"
                | "save_tensors"
                | "load_tensors"
        )
        || FUSED.contains(&name)
}

pub fn is_method(name: &str) -> bool {
    is_primitive(name)
        && !CREATE.contains(&name)
        && !matches!(
            name,
            "stack" | "where" | "device" | "memory" | "save_tensors" | "load_tensors"
        )
        && !FUSED.contains(&name)
        && !FILES.contains(&name)
}

fn tensor(dtype: Prim, dims: Shape) -> Type {
    Type::Tensor { dtype, dims }
}

struct Call<'a> {
    name: &'a str,
    args: &'a [Arg],
    /// The arguments without a name, and how many are used.
    next: usize,
    used: Vec<bool>,
}

impl Call<'_> {
    fn wrong(&self, what: &str) -> ShapeError {
        ShapeError {
            code: "E0402",
            title: format!("wrong arguments for `{}`", self.name),
            label: what.to_string(),
            help: usage(self.name).to_string(),
        }
    }

    /// The next positional argument, or the one called `name`.
    fn get(&mut self, name: &str) -> Option<usize> {
        if let Some(i) = self
            .args
            .iter()
            .position(|a| a.name.as_deref() == Some(name))
        {
            self.used[i] = true;
            return Some(i);
        }
        if self.next < self.args.len() && self.args[self.next].name.is_none() {
            self.next += 1;
            self.used[self.next - 1] = true;
            return Some(self.next - 1);
        }
        None
    }

    fn tensor(&mut self, name: &str) -> Res<(usize, Prim, Shape)> {
        match self.get(name).map(|i| (i, &self.args[i].ty)) {
            Some((i, Type::Tensor { dtype, dims })) => Ok((i, *dtype, dims.clone())),
            Some((_, t)) => Err(self.wrong(&format!("`{name}` is {t}, not a tensor"))),
            None => Err(self.wrong(&format!("`{name}` is missing"))),
        }
    }

    fn float_tensor(&mut self, name: &str) -> Res<(usize, Prim, Shape)> {
        let (i, p, s) = self.tensor(name)?;
        if !p.is_float() {
            return err(
                "E0419",
                &format!("`{}` needs a float tensor", self.name),
                format!("found {}", self.args[i].ty),
                "convert with .to_f32()",
            );
        }
        Ok((i, p, s))
    }

    fn f32_tensors<const N: usize>(&mut self, names: [&str; N]) -> Res<[(usize, Shape); N]> {
        let mut out = std::array::from_fn(|_| (0, vec![]));
        for (o, name) in out.iter_mut().zip(names) {
            let (i, p, s) = self.tensor(name)?;
            if p != Prim::F32 {
                return Err(self.wrong(&format!("`{name}` is {}", self.args[i].ty)));
            }
            *o = (i, s);
        }
        Ok(out)
    }

    /// An integer or bool that must be written as a literal (an axis, `keepdim`).
    fn literal(&mut self, name: &str) -> Res<Option<i64>> {
        let Some(i) = self.get(name) else {
            return Ok(None);
        };
        match self.args[i].literal {
            Some(v) => Ok(Some(v)),
            None => Err(self.wrong(&format!(
                "`{name}` must be written as a number or True/False here"
            ))),
        }
    }

    fn number(&mut self, name: &str) -> Res<usize> {
        match self.get(name) {
            Some(i) if self.args[i].ty.is_numeric() => Ok(i),
            Some(i) => Err(self.wrong(&format!("`{name}` is {}", self.args[i].ty))),
            None => Err(self.wrong(&format!("`{name}` is missing"))),
        }
    }

    fn typed(&mut self, name: &str, ty: &Type) -> Res<usize> {
        match self.get(name) {
            Some(i) if self.args[i].ty == *ty => Ok(i),
            Some(i) => Err(self.wrong(&format!("`{name}` is {}", self.args[i].ty))),
            None => Err(self.wrong(&format!("`{name}` is missing"))),
        }
    }

    fn packed(&mut self, name: &str) -> Res<usize> {
        Ok(self.packed_shape(name)?.0)
    }

    fn packed_shape(&mut self, name: &str) -> Res<(usize, Shape)> {
        let (i, p, s) = self.tensor(name)?;
        match p {
            Prim::Packed => Ok((i, s)),
            _ => Err(self.wrong(&format!("`{name}` is {}", self.args[i].ty))),
        }
    }

    /// All remaining positional arguments, as sizes.
    fn sizes(&mut self) -> Res<(Vec<usize>, Shape)> {
        let (mut at, mut dims) = (Vec::new(), Vec::new());
        while self.next < self.args.len() && self.args[self.next].name.is_none() {
            let i = self.next;
            if !self.args[i].ty.is_int() {
                return Err(self.wrong(&format!("a size is {}", self.args[i].ty)));
            }
            if let Some(v) = self.args[i].literal
                && (v < -1 || v == -1 && self.name != "reshape")
            {
                return Err(self.wrong(&format!("a size cannot be {v}")));
            }
            self.used[i] = true;
            self.next += 1;
            at.push(i);
            dims.push(self.args[i].dim.clone());
        }
        Ok((at, dims))
    }

    fn done(&self) -> Res<()> {
        match self.used.iter().position(|u| !u) {
            None => Ok(()),
            Some(i) => Err(self.wrong(&match &self.args[i].name {
                Some(n) => format!("there is no argument `{n}`"),
                None => "too many arguments".to_string(),
            })),
        }
    }
}

/// Position `axis` of a shape, counted from the end when negative. None: unknown rank.
fn axis_of(name: &str, s: &[Dim], axis: i64) -> Res<Option<usize>> {
    if is_unknown(s) {
        return Ok(None);
    }
    let rest = s.iter().position(|d| matches!(d, Dim::Rest(_)));
    let n = s.len() as i64;
    let at = if axis < 0 { n + axis } else { axis };
    let hidden = rest.is_some_and(|r| {
        let r = r as i64;
        if axis < 0 { at <= r } else { at >= r }
    });
    if hidden {
        return err(
            "E0418",
            &format!("dimension {axis} is not known here"),
            format!("the tensor is {}", show(s)),
            "count from the side of `*...` where the dimension is named (-1 is the last)",
        );
    }
    if at < 0 || at >= n {
        return err(
            "E0418",
            &format!("`{name}` of a dimension that does not exist"),
            format!("dimension {axis} of {}", show(s)),
            format!(
                "this tensor has {n} dimension{}",
                if n == 1 { "" } else { "s" }
            ),
        );
    }
    Ok(Some(at as usize))
}

fn product(s: &[Dim]) -> Option<u128> {
    s.iter().try_fold(1u128, |p, d| match d {
        Dim::Size(n) => p.checked_mul(*n),
        _ => None,
    })
}

/// How to call a primitive, for error messages and for editors.
pub fn usage(name: &str) -> &'static str {
    match name {
        "where" => "orb.where(condition, a, b)",
        "sum" | "mean" | "max" | "min" => "x.sum(), x.sum(axis), x.sum(axis, keepdim=True)",
        "argmax" => "x.argmax(axis)",
        "top" => "x.top(count)",
        "matmul" => "x.matmul(y), or x @ y",
        "reshape" => "x.reshape(2, -1): the new sizes, one of them may be -1",
        "permute" => "x.permute(2, 0, 1): every dimension once",
        "transpose" => "x.transpose(-2, -1)",
        "expand" => "x.expand(4, 3): the new sizes; only dimensions of size 1 grow",
        "unsqueeze" | "squeeze" => "x.unsqueeze(axis), x.squeeze(axis)",
        "flatten" => "x.flatten(first): joins the dimensions from `first` on",
        "slice" => "x.slice(axis, start, end)",
        "select" => "x.select(axis, index), or x[index] for the first dimension",
        "concat" | "stack" => "orb.concat([a, b], axis)",
        "gather" => "x.gather(axis, index)",
        "scatter_add" => "x.scatter_add(axis, index, values)",
        "take" => "x.take(index): the rows of x at the positions in `index`",
        "zeros" | "ones" => "orb.zeros(2, 3)",
        "full" => "orb.full(value, 2, 3)",
        "arange" => "orb.arange(n)",
        "rand" | "randn" => "orb.randn(seed, 2, 3)",
        "tensor" => "orb.tensor([1.0, 2.0]) or orb.tensor([[1.0], [2.0]])",
        "size" => "x.size(axis)",
        "format" => "x.format(): how a packed tensor is stored, for example \"q4_k\"",
        "to" => "x.to(device)",
        "device" => "orb.device(\"gpu\"): the GPU, or the CPU when there is none",
        "device_of" => "x.device_of()",
        "rand_like" => "x.rand_like(seed)",
        "save_tensors" => "orb.save_tensors(path, names, tensors)",
        "load_tensors" => "orb.load_tensors(path, names)",
        "memory" => {
            "orb.memory(0): bytes in tensors now; 1: the most so far; 2: kept for reuse; 3: requests to the system"
        }
        "maximum" | "minimum" | "pow" => "x.maximum(y)",
        _ => "x.name() without arguments",
    }
}

/// Resolve a call of primitive `name`.
pub fn op_call(name: &str, args: &[Arg]) -> Res<OpCall> {
    let mut c = Call {
        name,
        args,
        next: 0,
        used: vec![false; args.len()],
    };
    let r = rule(&mut c)?;
    c.done()?;
    Ok(r)
}

fn call(op: &'static str, args: Vec<usize>, ints: Vec<i64>, result: Type) -> Res<OpCall> {
    Ok(OpCall {
        op,
        args,
        ints,
        result,
    })
}

fn known(list: &[&'static str], name: &str) -> Option<&'static str> {
    list.iter().find(|n| **n == name).copied()
}

fn rule(c: &mut Call) -> Res<OpCall> {
    let name = c.name;
    if !PACKED.contains(&name)
        && !FILES.contains(&name)
        && let Some(a) = c.args.iter().find(|a| is_packed(&a.ty))
    {
        return Err(packed_error(&a.ty));
    }
    if let Some(op) = known(&UNARY, name) {
        let (x, p, s) = if matches!(name, "neg" | "abs") {
            c.tensor("x")?
        } else {
            c.float_tensor("x")?
        };
        return call(op, vec![x], vec![], tensor(p, s));
    }
    if let Some(op) = known(&BINARY, name) {
        let (x, p, s) = c.tensor("x")?;
        let Some(y) = c.get("y") else {
            return Err(c.wrong("`y` is missing"));
        };
        let dims = match &c.args[y].ty {
            Type::Tensor { dtype, dims } if *dtype == p => broadcast(&s, dims)?,
            t if t.is_numeric() => s,
            t => {
                return err(
                    "E0419",
                    "element types differ",
                    format!("{} and {t}", c.args[x].ty),
                    "convert one of them, for example with .to_f32()",
                );
            }
        };
        return call(op, vec![x, y], vec![], tensor(p, dims));
    }
    match name {
        "where" => {
            let (w, _, ws) = c.tensor("condition")?;
            let (Some(a), Some(b)) = (c.get("a"), c.get("b")) else {
                return Err(c.wrong("`a` or `b` is missing"));
            };
            let mut dims = ws;
            let mut dtype = None;
            for i in [a, b] {
                match &c.args[i].ty {
                    Type::Tensor { dtype: d, dims: s } => {
                        if dtype.is_some_and(|x| x != *d) {
                            return err(
                                "E0419",
                                "element types differ",
                                format!("{} and {}", c.args[a].ty, c.args[b].ty),
                                "",
                            );
                        }
                        dtype = Some(*d);
                        dims = broadcast(&dims, s)?;
                    }
                    t if t.is_numeric() => {}
                    t => return Err(c.wrong(&format!("found {t}"))),
                }
            }
            let dtype = dtype.unwrap_or(Prim::F32);
            call("where", vec![w, a, b], vec![], tensor(dtype, dims))
        }
        "sum" | "mean" | "max" | "min" | "argmax" => {
            let (x, p, s) = if name == "mean" {
                c.float_tensor("x")?
            } else {
                c.tensor("x")?
            };
            let axis = c.literal("axis")?;
            let keep = name != "argmax" && c.literal("keepdim")?.unwrap_or(0) != 0;
            let op = known(&["sum", "mean", "max", "min", "argmax"], name).unwrap_or("sum");
            let mut ints = vec![i64::from(keep)];
            let p = if name == "argmax" { Prim::I64 } else { p };
            let Some(axis) = axis else {
                if name == "argmax" {
                    return Err(c.wrong("`axis` is missing"));
                }
                let dims = match keep {
                    false => vec![],
                    true if has_rest(&s) => unknown(),
                    true => vec![Dim::Size(1); s.len()],
                };
                return call(op, vec![x], ints, tensor(p, dims));
            };
            ints.push(axis);
            let dims = match axis_of(name, &s, axis)? {
                None => unknown(),
                Some(k) => {
                    let mut d = s;
                    if keep {
                        d[k] = Dim::Size(1);
                    } else {
                        d.remove(k);
                    }
                    d
                }
            };
            call(op, vec![x], ints, tensor(p, dims))
        }
        "matmul" => {
            let (x, p, s) = c.float_tensor("x")?;
            let (y, q, t) = c.float_tensor("y")?;
            if p != q {
                return err(
                    "E0419",
                    "element types differ",
                    format!("{} @ {}", c.args[x].ty, c.args[y].ty),
                    "",
                );
            }
            call("matmul", vec![x, y], vec![], tensor(p, matmul(&s, &t)?))
        }
        "reshape" | "expand" => {
            let (x, p, s) = c.tensor("x")?;
            let (at, mut dims) = c.sizes()?;
            if name == "expand" {
                if !is_unknown(&s) && broadcast(&s, &dims).is_ok_and(|b| fits(&b, &dims) == Fit::No)
                    || broadcast(&s, &dims).is_err()
                {
                    return err(
                        "E0417",
                        "a tensor cannot be expanded to this shape",
                        format!("{} to {}", show(&s), show(&dims)),
                        "only dimensions of size 1 grow",
                    );
                }
                let args = std::iter::once(x).chain(at).collect();
                return call("expand", args, vec![], tensor(p, dims));
            }
            let guess = at.iter().position(|i| c.args[*i].literal == Some(-1));
            if let Some(g) = guess {
                let others: Vec<Dim> = (0..dims.len())
                    .filter(|k| *k != g)
                    .map(|k| dims[k].clone())
                    .collect();
                dims[g] = match (product(&s), product(&others)) {
                    (Some(all), Some(o)) if o > 0 && all % o == 0 => Dim::Size(all / o),
                    (Some(all), Some(_)) => {
                        return err(
                            "E0417",
                            "a reshape must keep the number of items",
                            format!("{} has {all} items", show(&s)),
                            format!("no size for -1 makes {} fit", show(&dims)),
                        );
                    }
                    _ => {
                        // `[B, 28, 28]` to `[B, -1]`: the same names on both sides cancel.
                        let mut left = s.clone();
                        let cancels = others.iter().all(|d| {
                            let at = left.iter().position(|l| l == d && *d != Dim::Dyn);
                            at.is_some_and(|i| {
                                left.remove(i);
                                true
                            })
                        });
                        match product(&left) {
                            Some(n) if cancels => Dim::Size(n),
                            _ if cancels && left.len() == 1 => left.remove(0),
                            _ => Dim::Dyn,
                        }
                    }
                };
            } else if let (Some(a), Some(b)) = (product(&s), product(&dims))
                && a != b
            {
                return err(
                    "E0417",
                    "a reshape must keep the number of items",
                    format!("{} has {a} items, {} has {b}", show(&s), show(&dims)),
                    "",
                );
            }
            let args = std::iter::once(x).chain(at).collect();
            call("reshape", args, vec![], tensor(p, dims))
        }
        "permute" => {
            let (x, p, s) = c.tensor("x")?;
            let mut axes = Vec::new();
            while let Some(a) = c.literal("axes")? {
                axes.push(a);
            }
            if is_unknown(&s) {
                let dims = vec![Dim::Dyn; axes.len()];
                return call("permute", vec![x], axes, tensor(p, dims));
            }
            let mut seen = vec![false; s.len()];
            let mut dims = Vec::new();
            for a in &axes {
                if let Some(k) = axis_of(name, &s, *a)? {
                    seen[k] = true;
                    dims.push(s[k].clone());
                }
            }
            if axes.len() != s.len() || seen.contains(&false) {
                return err(
                    "E0418",
                    "`permute` needs every dimension once",
                    format!("the tensor is {}", show(&s)),
                    "",
                );
            }
            call("permute", vec![x], axes, tensor(p, dims))
        }
        "transpose" => {
            let (x, p, mut s) = c.tensor("x")?;
            let (Some(a), Some(b)) = (c.literal("a")?, c.literal("b")?) else {
                return Err(c.wrong("two dimensions are needed"));
            };
            if let (Some(i), Some(j)) = (axis_of(name, &s, a)?, axis_of(name, &s, b)?) {
                s.swap(i, j);
            }
            call("transpose", vec![x], vec![a, b], tensor(p, s))
        }
        "unsqueeze" | "squeeze" => {
            let (x, p, mut s) = c.tensor("x")?;
            let Some(axis) = c.literal("axis")? else {
                return Err(c.wrong("`axis` is missing"));
            };
            if name == "squeeze" {
                if let Some(k) = axis_of(name, &s, axis)? {
                    if !matches!(s[k], Dim::Size(1) | Dim::Dyn) {
                        return err(
                            "E0417",
                            "`squeeze` removes a dimension of size 1",
                            format!("dimension {axis} of {} is {}", show(&s), s[k]),
                            "",
                        );
                    }
                    s.remove(k);
                }
                return call("squeeze", vec![x], vec![axis], tensor(p, s));
            }
            if !is_unknown(&s) {
                // A new dimension may also go after the last one.
                s.push(Dim::Size(1));
                let k = axis_of(name, &s, axis)?.unwrap_or(0);
                s.pop();
                s.insert(k, Dim::Size(1));
            }
            call("unsqueeze", vec![x], vec![axis], tensor(p, s))
        }
        "flatten" => {
            let (x, p, s) = c.tensor("x")?;
            let first = c.literal("first")?.unwrap_or(0);
            if s.is_empty() && first == 0 {
                let dims = vec![Dim::Size(1)];
                return call("flatten", vec![x], vec![0], tensor(p, dims));
            }
            let dims = match axis_of(name, &s, first)? {
                Some(k) if !has_rest(&s) => {
                    let mut d = s[..k].to_vec();
                    d.push(match (product(&s[k..]), &s[k..]) {
                        (Some(n), _) => Dim::Size(n),
                        (None, [one]) => one.clone(),
                        _ => Dim::Dyn,
                    });
                    d
                }
                _ => unknown(),
            };
            call("flatten", vec![x], vec![first], tensor(p, dims))
        }
        "slice" | "select" => {
            let (x, p, mut s) = c.tensor("x")?;
            let Some(axis) = c.literal("axis")? else {
                return Err(c.wrong("`axis` is missing"));
            };
            let k = axis_of(name, &s, axis)?;
            let size = k.and_then(|k| match &s[k] {
                Dim::Size(n) => i64::try_from(*n).ok(),
                _ => None,
            });
            if name == "select" {
                let i = c.number("index")?;
                if let (Some(v), Some(n)) = (c.args[i].literal, size)
                    && (v < 0 || v >= n)
                {
                    return err(
                        "E0417",
                        "index out of range",
                        format!("position {v} of a dimension of size {n}"),
                        "",
                    );
                }
                if let Some(k) = k {
                    s.remove(k);
                }
                return call("select", vec![x, i], vec![axis], tensor(p, s));
            }
            let (a, b) = (c.number("start")?, c.number("end")?);
            let (from, to) = (c.args[a].literal, c.args[b].literal);
            let past = to.zip(size).is_some_and(|(t, n)| t > n);
            let reversed = from.zip(to).is_some_and(|(f, t)| f > t);
            if past || reversed || from.is_some_and(|f| f < 0) {
                return err(
                    "E0417",
                    "slice out of range",
                    format!("dimension {axis} of {}", show(&s)),
                    "a slice goes from `start` up to, not including, `end`",
                );
            }
            if let Some(k) = k {
                s[k] = match (from, to) {
                    (Some(f), Some(t)) => Dim::Size((t - f) as u128),
                    (Some(0), None) => c.args[b].dim.clone(),
                    _ => Dim::Dyn,
                };
            }
            call("slice", vec![x, a, b], vec![axis], tensor(p, s))
        }
        "concat" | "stack" => {
            let Some(l) = c.get("tensors") else {
                return Err(c.wrong("`tensors` is missing"));
            };
            let Type::List(e) = &c.args[l].ty else {
                return Err(c.wrong(&format!("found {}", c.args[l].ty)));
            };
            let Type::Tensor { dtype, dims } = &**e else {
                return Err(c.wrong(&format!("found {}", c.args[l].ty)));
            };
            let axis = c.literal("axis")?.unwrap_or(0);
            let mut s = dims.clone();
            if name == "stack" {
                if !is_unknown(&s) {
                    s.push(Dim::Dyn);
                    let k = axis_of(name, &s, axis)?.unwrap_or(0);
                    s.pop();
                    s.insert(k, Dim::Dyn);
                }
                return call("stack", vec![l], vec![axis], tensor(*dtype, s));
            }
            if let Some(k) = axis_of(name, &s, axis)? {
                s[k] = Dim::Dyn;
            }
            call("concat", vec![l], vec![axis], tensor(*dtype, s))
        }
        "gather" | "scatter_add" | "take" => {
            let (x, p, s) = c.tensor("x")?;
            let axis = if name == "take" {
                0
            } else {
                match c.literal("axis")? {
                    Some(a) => a,
                    None => return Err(c.wrong("`axis` is missing")),
                }
            };
            let k = axis_of(name, &s, axis)?;
            let (i, ip, is) = c.tensor("index")?;
            if !ip.is_int() {
                return err(
                    "E0419",
                    "an index tensor holds integers",
                    format!("found {}", c.args[i].ty),
                    "convert with .to_i64()",
                );
            }
            if name == "take" {
                let dims = if is_unknown(&s) || has_rest(&s[1..]) && has_rest(&is) {
                    unknown()
                } else {
                    [is, s[1..].to_vec()].concat()
                };
                return call("take", vec![x, i], vec![], tensor(p, dims));
            }
            if k.is_some() && !has_rest(&is) && !has_rest(&s) && is.len() != s.len() {
                return err(
                    "E0418",
                    "the index needs as many dimensions as the tensor",
                    format!("{} and {}", show(&s), show(&is)),
                    "",
                );
            }
            if name == "gather" {
                return call("gather", vec![x, i], vec![axis], tensor(p, is));
            }
            let (v, vp, _) = c.tensor("values")?;
            if vp != p {
                return err(
                    "E0419",
                    "element types differ",
                    format!("{} and {}", c.args[x].ty, c.args[v].ty),
                    "",
                );
            }
            call("scatter_add", vec![x, i, v], vec![axis], tensor(p, s))
        }
        "_map" => {
            let path = c.typed("path", &STR)?;
            let bytes = tensor(Prim::Packed, vec![Dim::Dyn]);
            call("map", vec![path], vec![], bytes)
        }
        "_view" => {
            let (file, at) = (c.packed("file")?, c.typed("at", &I64)?);
            let (format, dims) = (c.typed("format", &STR)?, c.typed("dims", &Type::list(I64))?);
            let args = vec![file, at, format, dims];
            call("view", args, vec![], tensor(Prim::Packed, unknown()))
        }
        "_touch" => {
            let file = c.packed("file")?;
            call("touch", vec![file], vec![], NONE)
        }
        "_int_at" => {
            let (file, at) = (c.packed("file")?, c.typed("at", &I64)?);
            let (size, sign) = (c.typed("size", &I64)?, c.typed("sign", &BOOL)?);
            call("int_at", vec![file, at, size, sign], vec![], I64)
        }
        "_float_at" | "_text_at" => {
            let (file, at) = (c.packed("file")?, c.typed("at", &I64)?);
            let args = vec![file, at, c.typed("size", &I64)?];
            if name == "_text_at" {
                return call("text_at", args, vec![], STR);
            }
            call("float_at", args, vec![], Type::Prim(Prim::F64))
        }
        "format" => {
            let x = c.packed("x")?;
            call("format", vec![x], vec![], STR)
        }
        "to_f32" | "to_f64" | "to_i32" | "to_i64" => {
            let (x, from, s) = c.tensor("x")?;
            if from == Prim::Packed {
                return call("unpack", vec![x], vec![], tensor(Prim::F32, s));
            }
            let to = match name {
                "to_f32" => Prim::F32,
                "to_f64" => Prim::F64,
                "to_i32" => Prim::I32,
                _ => Prim::I64,
            };
            call("cast", vec![x], vec![], tensor(to, s))
        }
        "zeros" | "ones" => {
            let (at, dims) = c.sizes()?;
            let op = if name == "zeros" { "zeros" } else { "ones" };
            call(op, at, vec![], tensor(Prim::F32, dims))
        }
        "full" => {
            let v = c.number("value")?;
            let (at, dims) = c.sizes()?;
            let args = std::iter::once(v).chain(at).collect();
            call("full", args, vec![], tensor(Prim::F32, dims))
        }
        "zeros_like" | "ones_like" | "detach" => {
            let (x, p, s) = c.tensor("x")?;
            let op = known(&["zeros_like", "ones_like", "detach"], name).unwrap_or("detach");
            call(op, vec![x], vec![], tensor(p, s))
        }
        "arange" => {
            let n = c.number("n")?;
            let dims = vec![c.args[n].dim.clone()];
            call("arange", vec![n], vec![], tensor(Prim::I64, dims))
        }
        "rand" | "randn" => {
            let seed = c.number("seed")?;
            let (at, dims) = c.sizes()?;
            let op = if name == "rand" { "rand" } else { "randn" };
            let args = std::iter::once(seed).chain(at).collect();
            call(op, args, vec![], tensor(Prim::F32, dims))
        }
        "tensor" => {
            let Some(l) = c.get("values") else {
                return Err(c.wrong("`values` is missing"));
            };
            let mut t = &c.args[l].ty;
            let mut rank = 0;
            while let Type::List(e) = t {
                rank += 1;
                t = e;
            }
            let p = match t.prim() {
                Some(p) if (1..=2).contains(&rank) => p,
                _ => return Err(c.wrong(&format!("found {}", c.args[l].ty))),
            };
            // Number lists are f64 and i64 by default; tensors are f32 by default (DQ-60).
            let p = if p == Prim::F64 { Prim::F32 } else { p };
            if !matches!(p, Prim::F32 | Prim::I32 | Prim::I64) {
                return Err(c.wrong(&format!("found {}", c.args[l].ty)));
            }
            let mut dims = vec![Dim::Dyn; rank];
            dims[0] = c.args[l].dim.clone();
            call("tensor", vec![l], vec![], tensor(p, dims))
        }
        "top" => {
            let (x, _, s) = c.tensor("x")?;
            if s.len() != 1 && !is_unknown(&s) {
                return err(
                    "E0418",
                    "`top` needs a tensor with one dimension",
                    format!("this one is {}", show(&s)),
                    "",
                );
            }
            let count = c.typed("count", &I64)?;
            call(
                "top",
                vec![x, count],
                vec![],
                tensor(Prim::I64, vec![Dim::Dyn]),
            )
        }
        "item" => {
            let (x, p, s) = c.tensor("x")?;
            if product(&s).is_some_and(|n| n != 1) {
                return err(
                    "E0417",
                    "`item` needs a tensor with one item",
                    format!("this one is {}", show(&s)),
                    "",
                );
            }
            call("item", vec![x], vec![], Type::Prim(p))
        }
        "tolist" => {
            let (x, p, s) = c.tensor("x")?;
            if s.len() != 1 && !is_unknown(&s) {
                return err(
                    "E0418",
                    "`tolist` needs a tensor with one dimension",
                    format!("this one is {}", show(&s)),
                    "use .flatten() first",
                );
            }
            call("tolist", vec![x], vec![], Type::list(Type::Prim(p)))
        }
        "device" => {
            let Some(i) = c.get("name") else {
                return Err(c.wrong("`name` is missing"));
            };
            if c.args[i].ty != STR {
                return Err(c.wrong(&format!("found {}", c.args[i].ty)));
            }
            call("device", vec![i], vec![], I64)
        }
        "rand_like" => {
            let (x, _, s) = c.float_tensor("x")?;
            let seed = c.number("seed")?;
            call("rand_like", vec![x, seed], vec![], tensor(Prim::F32, s))
        }
        "save_tensors" | "load_tensors" => {
            let list = Type::list(tensor(Prim::F32, unknown()));
            let mut at = Vec::new();
            for (what, ty) in [
                ("path", STR),
                ("names", Type::list(STR)),
                ("tensors", list.clone()),
            ] {
                if name == "load_tensors" && what == "tensors" {
                    break;
                }
                match c.get(what) {
                    Some(i) if compatible(&c.args[i].ty, &ty) != Fit::No => at.push(i),
                    Some(i) => return Err(c.wrong(&format!("`{what}` is {}", c.args[i].ty))),
                    None => return Err(c.wrong(&format!("`{what}` is missing"))),
                }
            }
            if name == "save_tensors" {
                return call("save_tensors", at, vec![], NONE);
            }
            call("load_tensors", at, vec![], list)
        }
        "_gelu" => {
            let (x, p, s) = c.float_tensor("x")?;
            call("gelu", vec![x], vec![], tensor(p, s))
        }
        "_linear" => {
            let [x, w, b] = c.f32_tensors(["x", "weight", "bias"])?;
            let mut turned = w.1;
            turned.reverse();
            let dims = matmul(&x.1, &turned)?;
            call(
                "linear",
                vec![x.0, w.0, b.0],
                vec![],
                tensor(Prim::F32, dims),
            )
        }
        "_layer_norm" => {
            let [x, w, b] = c.f32_tensors(["x", "weight", "bias"])?;
            let eps = c.number("eps")?;
            let args = vec![x.0, w.0, b.0, eps];
            call("layer_norm", args, vec![], tensor(Prim::F32, x.1))
        }
        "_attention" => {
            let [q, k, v] = c.f32_tensors(["q", "k", "v"])?;
            let Some(causal) = c.get("causal") else {
                return Err(c.wrong("`causal` is missing"));
            };
            let args = vec![q.0, k.0, v.0, causal];
            call("attention", args, vec![], tensor(Prim::F32, q.1))
        }
        "_project_normed" => {
            let [x, norm] = c.f32_tensors(["x", "norm"])?;
            let eps = c.number("eps")?;
            let packed = Type::list(tensor(Prim::Packed, vec![Dim::Dyn, Dim::Dyn]));
            let floats = Type::list(tensor(Prim::F32, vec![Dim::Dyn]));
            let (w, bias) = (c.typed("weights", &packed)?, c.typed("biases", &floats)?);
            let mut dims = x.1;
            if let Some(d) = dims.last_mut() {
                *d = Dim::Dyn;
            }
            let args = vec![x.0, norm.0, eps, w, bias];
            call("project_normed", args, vec![], tensor(Prim::F32, dims))
        }
        "_project_gated" => {
            let [x] = c.f32_tensors(["x"])?;
            let (w, s) = c.packed_shape("weight")?;
            let [bias] = c.f32_tensors(["bias"])?;
            let mut dims = x.1;
            if let (Some(d), Some(n)) = (dims.last_mut(), s.first()) {
                *d = n.clone();
            }
            let args = vec![x.0, w, bias.0, c.number("least")?];
            call("project_gated", args, vec![], tensor(Prim::F32, dims))
        }
        "_experts" => {
            let [x, norm] = c.f32_tensors(["x", "norm"])?;
            let eps = c.number("eps")?;
            let [router] = c.f32_tensors(["router"])?;
            let (gate, up, down) = (c.packed("gate")?, c.packed("up")?, c.packed("down")?);
            let used = c.typed("used", &I64)?;
            let args = vec![x.0, norm.0, eps, router.0, gate, up, down, used];
            call("experts", args, vec![], tensor(Prim::F32, x.1))
        }
        "_silent" => {
            let [x, norm] = c.f32_tensors(["x", "norm"])?;
            let eps = c.number("eps")?;
            let (gate, up, turned) = (c.packed("gate")?, c.packed("up")?, c.packed("turned")?);
            let args = vec![x.0, norm.0, eps, gate, up, turned, c.number("least")?];
            call("silent", args, vec![], tensor(Prim::F32, x.1))
        }
        "_turned" => {
            let (w, mut dims) = c.packed_shape("weight")?;
            dims.reverse();
            call("turned", vec![w], vec![], tensor(Prim::Packed, dims))
        }
        "_neurons" => call("neurons", vec![c.typed("which", &I64)?], vec![], I64),
        "_project" => {
            let [x] = c.f32_tensors(["x"])?;
            let (w, mut turned) = c.packed_shape("weight")?;
            let [bias] = c.f32_tensors(["bias"])?;
            turned.reverse();
            let dims = matmul(&x.1, &turned)?;
            let args = vec![x.0, w, bias.0];
            call("project", args, vec![], tensor(Prim::F32, dims))
        }
        "_rows" => {
            let (w, s) = c.packed_shape("weight")?;
            let (index, _, mut dims) = c.tensor("index")?;
            dims.extend(s.into_iter().skip(1));
            call("rows", vec![w, index], vec![], tensor(Prim::F32, dims))
        }
        "_turn" => {
            let [x, cos, sin] = c.f32_tensors(["x", "cos", "sin"])?;
            let (at, next) = (c.typed("at", &I64)?, c.typed("next", &BOOL)?);
            let args = vec![x.0, cos.0, sin.0, at, next];
            call("turn", args, vec![], tensor(Prim::F32, x.1))
        }
        "_attend" => {
            let [q, k, v] = c.f32_tensors(["q", "keys", "values"])?;
            let args = vec![q.0, k.0, v.0, c.typed("at", &I64)?];
            call("attend", args, vec![], tensor(Prim::F32, q.1))
        }
        "device_of" => {
            let (x, ..) = c.tensor("x")?;
            call("device_of", vec![x], vec![], I64)
        }
        "memory" => {
            let what = c.literal("what")?.unwrap_or(0);
            call("memory", vec![], vec![what], I64)
        }
        "size" => {
            let (x, _, s) = c.tensor("x")?;
            let Some(axis) = c.literal("axis")? else {
                return Err(c.wrong("`axis` is missing"));
            };
            axis_of(name, &s, axis)?;
            call("size", vec![x], vec![axis], I64)
        }
        "ndim" | "numel" => {
            let (x, ..) = c.tensor("x")?;
            let op = if name == "ndim" { "ndim" } else { "numel" };
            call(op, vec![x], vec![], I64)
        }
        "to" => {
            let (x, p, s) = c.tensor("x")?;
            let d = c.number("device")?;
            call("to", vec![x, d], vec![], tensor(p, s))
        }
        _ => Err(c.wrong("this is not a tensor operation")),
    }
}

/// The dtype an elementwise operator works in, for a tensor of `dtype` and a number of type `t`.
pub fn number_fits(dtype: Prim, t: &Type) -> bool {
    t.is_int() || t.is_float() && dtype.is_float()
}

/// The default type of a tensor literal's items (DQ-60).
pub const DEFAULT: Type = F32;

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Shape {
        text.split_whitespace()
            .map(|t| match t.parse::<u128>() {
                Ok(n) => Dim::Size(n),
                Err(_) if t == "?" => Dim::Dyn,
                Err(_) => match t.strip_prefix('*') {
                    Some(r) => Dim::Rest(r.to_string()),
                    None => Dim::Name(t.to_string()),
                },
            })
            .collect()
    }

    #[test]
    fn broadcasting() {
        assert_eq!(broadcast(&s("B 3"), &s("3")).unwrap(), s("B 3"));
        assert_eq!(broadcast(&s("B 1 5"), &s("4 1")).unwrap(), s("B 4 5"));
        assert_eq!(broadcast(&s("? 3"), &s("2 3")).unwrap(), s("2 3"));
        assert_eq!(broadcast(&s("*S N"), &s("N")).unwrap(), s("*S N"));
        assert_eq!(broadcast(&s("*S"), &s("*S")).unwrap(), s("*S"));
        assert_eq!(broadcast(&s("B 3"), &s("4")).unwrap_err().code, "E0417");
        assert_eq!(broadcast(&s("B"), &s("C")).unwrap_err().code, "E0417");
        assert_eq!(broadcast(&s("*S"), &s("3")).unwrap_err().code, "E0417");
    }

    #[test]
    fn matrix_products() {
        assert_eq!(matmul(&s("B 784"), &s("784 10")).unwrap(), s("B 10"));
        assert_eq!(matmul(&s("B H T K"), &s("B H K T")).unwrap(), s("B H T T"));
        assert_eq!(matmul(&s("3 4"), &s("4")).unwrap(), s("3"));
        assert_eq!(matmul(&s("4"), &s("4 5")).unwrap(), s("5"));
        assert_eq!(matmul(&s("*S M K"), &s("K N")).unwrap(), s("*S M N"));
        let e = matmul(&s("B 784"), &s("128 10")).unwrap_err();
        assert_eq!(
            e.help,
            "matmul needs A[..., M, K] @ B[..., K, N]; got K=784 vs 128"
        );
    }

    #[test]
    fn solving_a_call() {
        let mut v = Solver::default();
        v.unify(&s("B N"), &s("32 784")).unwrap();
        v.unify(&s("N M"), &s("784 ?")).unwrap();
        assert_eq!(v.apply(&s("B M")), s("32 ?"));
        assert_eq!(v.unify(&s("N"), &s("10")).unwrap_err().code, "E0417");
        let mut v = Solver::default();
        v.unify(&s("*S N"), &s("2 3 4")).unwrap();
        assert_eq!(v.apply(&s("*S 1")), s("2 3 1"));
        assert_eq!(v.unify(&s("*S N"), &s("2 5 4")).unwrap_err().code, "E0417");
        assert_eq!(v.unify(&s("A B"), &s("1")).unwrap_err().code, "E0418");
    }

    #[test]
    fn fitting_and_joining() {
        assert_eq!(fits(&s("3 4"), &s("3 ?")), Fit::Yes);
        assert_eq!(fits(&s("? 4"), &s("3 4")), Fit::AtRunTime);
        assert_eq!(fits(&s("3 4"), &s("3 5")), Fit::No);
        assert_eq!(fits(&unknown(), &s("3")), Fit::AtRunTime);
        assert_eq!(fits(&s("3"), &unknown()), Fit::Yes);
        assert_eq!(join(&s("3 4"), &s("5 4")), s("? 4"));
        assert_eq!(join(&s("3"), &s("3 4")), unknown());
    }
}
