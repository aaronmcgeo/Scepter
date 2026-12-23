//! Fused kernels as Vulkan compute shaders (docs/gpu.md).
//!
//! Every [`Kernel`] becomes two SPIR-V modules that compute the same expression as the C loop of the CPU:
//! `map` writes one item per invocation, `reduce` folds up to `CHUNK` items per invocation. The runtime
//! (`runtime/gpu/sct_gpu.c`) fills in the shapes and runs them.
//!
//! **Buffers:** binding 0 holds the parameters, then one binding per input, then the result.
//!
//! **Parameters**, as 32-bit words (the C side has the same table):
//!
//! | Word | |
//! | --- | --- |
//! | 0 | `map`: the number of items; `reduce`: of results times chunks |
//! | 1 | the first one of this dispatch |
//! | 2, 3 | `reduce`: how many items make one result, and how far apart they are |
//! | 4, 5 | items per chunk, and chunks per result |
//! | 6 | `reduce`: divide the result by this (f32; 1 unless it is the last pass of a mean) |
//! | 8 to 15 | the shape that the items are counted in, outermost first |
//! | 16 + 9 i | input i: the offset of its first item, and its 8 strides |
//! | then 4 each | the scalars: as f32, as i32, and as i64 in two words |
//!
//! Specialization constant 0 is the number of dimensions, so that the driver removes the arithmetic for
//! the others; constant 1 says how `reduce` folds (0 sum, 2 max, 3 min).

mod math;
pub mod programs;
mod shader;

use rspirv::spirv::Op;
use scepter_ir::{KOp, Kernel};
use scepter_sema::Prim;

use shader::{Shader, Ty, V};

/// Invocations per workgroup.
const LOCAL: u32 = 64;
const MAX_DIMS: u32 = 8;
const SHAPE: u32 = 8;
const INPUTS: u32 = 16;
const PER_INPUT: u32 = 1 + MAX_DIMS;

/// A kernel for the GPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shaders {
    pub map: Vec<u32>,
    pub reduce: Vec<u32>,
    /// The device has to support 64-bit integers.
    pub int64: bool,
}

fn ty(p: Prim) -> Option<Ty> {
    match p {
        Prim::F32 => Some(Ty::F32),
        Prim::I32 => Some(Ty::I32),
        Prim::I64 => Some(Ty::I64),
        _ => None, // f64: many GPUs do not have it
    }
}

/// The shaders of a kernel, or None when it has to stay on the CPU.
pub fn shaders(k: &Kernel) -> Option<Shaders> {
    let int64 = k.nodes.iter().any(|(_, p)| *p == Prim::I64) || k.inputs.contains(&Prim::I64);
    Some(Shaders {
        map: module(k, int64, false)?,
        reduce: module(k, int64, true)?,
        int64,
    })
}

/// The kernel that only passes its input on: the later passes of a reduction use it.
pub fn same(p: Prim) -> Kernel {
    Kernel {
        inputs: vec![p],
        scalars: 0,
        nodes: vec![(KOp::Input(0), p)],
    }
}

pub fn add(p: Prim) -> Kernel {
    Kernel {
        inputs: vec![p, p],
        scalars: 0,
        nodes: vec![
            (KOp::Input(0), p),
            (KOp::Input(1), p),
            (KOp::Binary("add", 0, 1), p),
        ],
    }
}

fn module(k: &Kernel, int64: bool, reduce: bool) -> Option<Vec<u32>> {
    let out = ty(k.out())?;
    let inputs: Vec<Ty> = k.inputs.iter().map(|p| ty(*p)).collect::<Option<_>>()?;
    let mut s = Shader::new(int64);
    let params = s.buffer(0, Ty::U32, true);
    let bound: Vec<(u32, Ty)> = inputs
        .iter()
        .enumerate()
        .map(|(i, t)| (s.buffer(1 + i as u32, *t, true), *t))
        .collect();
    let result = s.buffer(1 + inputs.len() as u32, out, false);
    let dims = s.spec_constant(0, 1);
    let fold = s.spec_constant(1, 0);

    // The value of item `index`.
    let (value, index) = s.begin_function(out, Ty::U32);
    let offsets: Vec<u32> = inputs.iter().map(|_| s.local(Ty::U32)).collect();
    let rest = s.local(Ty::U32);
    s.begin_body();
    let at = positions(&mut s, params, dims, index, rest, &offsets);
    let items: Vec<V> = bound
        .iter()
        .zip(at)
        .map(|((buffer, t), at)| s.read(*buffer, *t, at))
        .collect();
    let v = expression(&mut s, k, &items, params)?;
    s.end_function(v);

    s.begin_main(LOCAL);
    let vars = reduce.then(|| (s.local(Ty::U32), s.local(out)));
    s.begin_body();
    let base = s.param(params, 1);
    let own = s.invocation();
    let me = s.bin(Op::IAdd, Ty::U32, own, base);
    let total = s.param(params, 0);
    let inside = s.bin(Op::ULessThan, Ty::Bool, me, total);
    let after = s.begin_if(inside);
    let v = match vars {
        None => s.call(value, out, me),
        Some((at, acc)) => {
            let (count, inner) = (s.param(params, 2), s.param(params, 3));
            let (chunk, chunks) = (s.param(params, 4), s.param(params, 5));
            // Result `which`, and which piece of it.
            let which = s.bin(Op::UDiv, Ty::U32, me, chunks);
            let piece = s.bin(Op::UMod, Ty::U32, me, chunks);
            let outer = s.bin(Op::UDiv, Ty::U32, which, inner);
            let within = s.bin(Op::UMod, Ty::U32, which, inner);
            let row = s.bin(Op::IMul, Ty::U32, outer, count);
            let row = s.bin(Op::IMul, Ty::U32, row, inner);
            let first = s.bin(Op::IAdd, Ty::U32, row, within);
            let from = s.bin(Op::IMul, Ty::U32, piece, chunk);
            let to = s.bin(Op::IAdd, Ty::U32, from, chunk);
            let short = s.bin(Op::ULessThan, Ty::Bool, count, to);
            let to = s.select(short, count, to);

            let (zero, two) = (s.u32(0), s.u32(2));
            let is_sum = s.bin(Op::IEqual, Ty::Bool, fold, zero);
            let is_max = s.bin(Op::IEqual, Ty::Bool, fold, two);
            let (nothing, low, high) = s.starts(out);
            let extreme = s.select(is_max, low, high);
            let start = s.select(is_sum, nothing, extreme);
            s.store(acc, start);
            let one = s.u32(1);
            let l = s.begin_loop(at, from, to);
            let far = s.bin(Op::IMul, Ty::U32, l.index, inner);
            let item = s.bin(Op::IAdd, Ty::U32, first, far);
            let x = s.call(value, out, item);
            let old = s.load(acc, out);
            let sum = s.add(old, x);
            let max = pick(&mut s, "maximum", x, old);
            let min = pick(&mut s, "minimum", x, old);
            let best = s.select(is_max, max, min);
            let new = s.select(is_sum, sum, best);
            s.store(acc, new);
            s.end_loop(l, one);
            let folded = s.load(acc, out);
            if out == Ty::F32 {
                let by = s.param(params, 6);
                let by = s.un(Op::Bitcast, Ty::F32, by);
                s.bin(Op::FDiv, Ty::F32, folded, by)
            } else {
                folded
            }
        }
    };
    s.write(result, me, v);
    s.end_if(after);
    s.finish()
}

/// Where item `number` of the shape is in each operand. `rest` and `offsets` are variables for it.
fn positions(
    s: &mut Shader,
    params: u32,
    dims: V,
    number: V,
    rest: u32,
    offsets: &[u32],
) -> Vec<V> {
    s.store(rest, number);
    for (i, o) in offsets.iter().enumerate() {
        let first = s.param(params, INPUTS + PER_INPUT * i as u32);
        s.store(*o, first);
    }
    // From the innermost dimension outwards: what is left of the number, modulo the size.
    for d in (0..MAX_DIMS).rev() {
        let number = s.u32(d);
        let exists = s.bin(Op::ULessThan, Ty::Bool, number, dims);
        let after = s.begin_if(exists);
        let left = s.load(rest, Ty::U32);
        let mut at = left;
        if d > 0 {
            let size = s.param(params, SHAPE + d);
            at = s.bin(Op::UMod, Ty::U32, left, size);
            let more = s.bin(Op::UDiv, Ty::U32, left, size);
            s.store(rest, more);
        }
        for (i, o) in offsets.iter().enumerate() {
            let stride = s.param(params, INPUTS + PER_INPUT * i as u32 + 1 + d);
            let step = s.bin(Op::IMul, Ty::U32, at, stride);
            let old = s.load(*o, Ty::U32);
            let new = s.bin(Op::IAdd, Ty::U32, old, step);
            s.store(*o, new);
        }
        s.end_if(after);
    }
    offsets.iter().map(|o| s.load(*o, Ty::U32)).collect()
}

/// The larger or smaller of two values; a NaN on either side is the result, as on the CPU.
fn pick(s: &mut Shader, op: &str, x: V, y: V) -> V {
    let float = x.ty == Ty::F32;
    let which = match (op == "maximum", float) {
        (true, true) => Op::FOrdGreaterThan,
        (false, true) => Op::FOrdLessThan,
        (true, false) => Op::SGreaterThan,
        (false, false) => Op::SLessThan,
    };
    let mut first = s.bin(which, Ty::Bool, x, y);
    if float {
        let nan = s.bin(Op::FUnordNotEqual, Ty::Bool, x, x);
        first = s.bin(Op::LogicalOr, Ty::Bool, first, nan);
    }
    s.select(first, x, y)
}

/// The nodes of the kernel, one after the other, as in the C loop.
fn expression(s: &mut Shader, k: &Kernel, items: &[V], params: u32) -> Option<V> {
    let mut v: Vec<V> = Vec::new();
    for (op, p) in &k.nodes {
        let t = ty(*p)?;
        let x = match op {
            KOp::Input(i) => *items.get(*i)?,
            KOp::Scalar(i) => {
                let at = INPUTS + PER_INPUT * k.inputs.len() as u32 + 4 * *i as u32;
                match t {
                    Ty::F32 => {
                        let w = s.param(params, at);
                        s.un(Op::Bitcast, Ty::F32, w)
                    }
                    Ty::I32 => {
                        let w = s.param(params, at + 1);
                        s.un(Op::Bitcast, Ty::I32, w)
                    }
                    _ => {
                        let (low, high) = (s.param(params, at + 2), s.param(params, at + 3));
                        s.join(low, high)
                    }
                }
            }
            KOp::Const(c) => s.constant(t, *c),
            KOp::Unary(f, x) => unary(s, f, v[*x])?,
            KOp::Binary("pow", x, y) => power(s, k, &v, *x, *y)?,
            KOp::Binary(f, x, y) => binary(s, f, v[*x], v[*y], t)?,
            KOp::Select(c, x, y) => {
                let zero = s.constant(v[*c].ty, 0.0);
                let set = s.compare("ne", v[*c], zero)?;
                s.select(set, v[*x], v[*y])
            }
            KOp::Cast(x) => s.convert(v[*x], t),
        };
        v.push(x);
    }
    v.pop()
}

fn unary(s: &mut Shader, f: &str, x: V) -> Option<V> {
    if x.ty != Ty::F32 {
        return match f {
            "neg" => Some(s.un(Op::SNegate, x.ty, x)),
            "abs" => {
                let zero = s.constant(x.ty, 0.0);
                let below = s.compare("lt", x, zero)?;
                let minus = s.un(Op::SNegate, x.ty, x);
                Some(s.select(below, minus, x))
            }
            _ => None,
        };
    }
    Some(match f {
        "neg" => s.un(Op::FNegate, Ty::F32, x),
        "abs" => math::abs(s, x),
        "floor" => math::floor(s, x),
        "sqrt" => math::sqrt(s, x),
        "rsqrt" => {
            let (one, r) = (s.f32(1.0), math::sqrt(s, x));
            s.div(one, r)
        }
        "exp" => math::exp(s, x),
        "log" => math::log(s, x),
        "sin" => math::sincos(s, x, 0),
        "cos" => math::sincos(s, x, 1),
        "tanh" => math::tanh(s, x),
        "erf" => math::erf(s, x),
        "gelu" => {
            let below = normal_below(s, x);
            s.mul(x, below)
        }
        // P(Z <= x) + x * density(x)
        "gelu_slope" => {
            let below = normal_below(s, x);
            let half = s.f32(-0.5);
            let square = s.mul(x, x);
            let square = s.mul(square, half);
            let (e, k) = (math::exp(s, square), s.f32(0.398_942_3));
            let density = s.mul(e, k);
            let more = s.mul(x, density);
            s.add(below, more)
        }
        _ => return None,
    })
}

/// The part of a normal distribution below x.
fn normal_below(s: &mut Shader, x: V) -> V {
    let (k, one, half) = (
        s.f32(std::f32::consts::FRAC_1_SQRT_2),
        s.f32(1.0),
        s.f32(0.5),
    );
    let t = s.mul(x, k);
    let t = math::erf(s, t);
    let t = s.add(t, one);
    s.mul(t, half)
}

fn binary(s: &mut Shader, f: &str, x: V, y: V, t: Ty) -> Option<V> {
    Some(match f {
        "add" => s.add(x, y),
        "sub" => s.sub(x, y),
        "mul" => s.mul(x, y),
        "div" if x.ty == Ty::F32 => s.div(x, y),
        "maximum" | "minimum" => pick(s, f, x, y),
        "lt" | "le" | "gt" | "ge" | "eq" | "ne" => {
            let holds = s.compare(f, x, y)?;
            let (one, zero) = (s.constant(t, 1.0), s.constant(t, 0.0));
            s.select(holds, one, zero)
        }
        _ => return None, // whole numbers: a division by zero behaves differently on every GPU
    })
}

/// `x ** y`, with the powers written out that are written out on the CPU.
fn power(s: &mut Shader, k: &Kernel, v: &[V], x: usize, y: usize) -> Option<V> {
    let (base, exponent) = (v[x], v[y]);
    let known = match k.nodes[y].0 {
        KOp::Const(c) => Some(c),
        _ => None,
    };
    if known == Some(1.0) {
        return Some(base);
    }
    if known == Some(2.0) || known == Some(3.0) {
        let square = s.mul(base, base);
        return Some(if known == Some(2.0) {
            square
        } else {
            s.mul(square, base)
        });
    }
    if base.ty != Ty::F32 {
        return None;
    }
    Some(if known == Some(-1.0) {
        let one = s.f32(1.0);
        s.div(one, base)
    } else if known == Some(0.5) {
        math::sqrt(s, base)
    } else {
        math::pow(s, base, exponent)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rspirv::binary::{Disassemble, parse_words};
    use rspirv::dr::Loader;

    /// One kernel per operation, and one with everything else that a node can be.
    pub(super) fn kernels() -> Vec<Kernel> {
        let mut out = Vec::new();
        for p in [Prim::F32, Prim::I32, Prim::I64] {
            out.extend([same(p), add(p)]);
        }
        for f in "neg exp log sqrt rsqrt sin cos tanh abs floor erf gelu gelu_slope".split(' ') {
            let mut k = same(Prim::F32);
            k.nodes.push((KOp::Unary(leak(f), 0), Prim::F32));
            out.push(k);
        }
        for f in "add sub mul div pow maximum minimum lt le gt ge eq ne".split(' ') {
            for p in [Prim::F32, Prim::I64] {
                let mut k = add(p);
                k.nodes[2].0 = KOp::Binary(leak(f), 0, 1);
                if p == Prim::F32 || !matches!(f, "div" | "pow") {
                    out.push(k);
                }
            }
        }
        for c in [1.0, 2.0, 3.0, -1.0, 0.5, 1.7] {
            let mut k = same(Prim::F32);
            k.nodes.push((KOp::Const(c), Prim::F32));
            k.nodes.push((KOp::Binary("pow", 0, 1), Prim::F32));
            out.push(k);
        }
        out.push(Kernel {
            inputs: vec![Prim::F32, Prim::I64],
            scalars: 3,
            nodes: vec![
                (KOp::Input(0), Prim::F32),
                (KOp::Input(1), Prim::I64),
                (KOp::Scalar(0), Prim::F32),
                (KOp::Scalar(1), Prim::I64),
                (KOp::Scalar(2), Prim::I32),
                (KOp::Binary("mul", 1, 3), Prim::I64),
                (KOp::Cast(5), Prim::F32),
                (KOp::Select(1, 0, 2), Prim::F32),
                (KOp::Binary("add", 6, 7), Prim::F32),
                (KOp::Cast(4), Prim::F32),
                (KOp::Binary("sub", 8, 9), Prim::F32),
                (KOp::Cast(10), Prim::I32),
            ],
        });
        out
    }

    fn leak(s: &str) -> &'static str {
        Box::leak(s.to_string().into_boxed_str())
    }

    #[test]
    fn every_operation_has_shaders_that_parse() {
        for k in kernels() {
            let s = shaders(&k).unwrap_or_else(|| panic!("{} has no shader", k.text()));
            for words in [&s.map, &s.reduce] {
                let mut loader = Loader::new();
                parse_words(words, &mut loader).unwrap_or_else(|e| panic!("{}: {e}", k.text()));
                let text = loader.module().disassemble();
                let wide = text.contains("OpCapability Int64");
                assert_eq!(wide, s.int64, "{}", k.text());
            }
        }
    }

    #[test]
    fn what_a_gpu_may_not_have_stays_on_the_cpu() {
        assert_eq!(shaders(&same(Prim::F64)), None);
        let mut k = add(Prim::I32);
        k.nodes[2].0 = KOp::Binary("div", 0, 1);
        assert_eq!(shaders(&k), None);
    }

    /// `SCEPTER_SPIRV_OUT=folder` writes the modules of this test there, for `spirv-val`
    /// (`python tasks.py gpu-test`).
    #[test]
    fn modules_can_be_written_out() {
        let Ok(dir) = std::env::var("SCEPTER_SPIRV_OUT") else {
            return;
        };
        std::fs::create_dir_all(&dir).unwrap();
        for (i, k) in kernels().iter().enumerate() {
            let s = shaders(k).unwrap();
            for (what, words) in [("map", &s.map), ("reduce", &s.reduce)] {
                let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                std::fs::write(format!("{dir}/{i:03}-{what}.spv"), bytes).unwrap();
            }
        }
        for p in programs::all() {
            let bytes: Vec<u8> = p.code.iter().flat_map(|w| w.to_le_bytes()).collect();
            std::fs::write(format!("{dir}/own-{}.spv", p.name), bytes).unwrap();
        }
    }
}
