//! The compute shaders that do not come from a kernel: copies, lookups, `argmax` and matrix products.
//!
//! They use the parameters of the kernels ([`super`]): the shape that is counted through in words 8 to 15
//! and an offset with strides for each operand from word 16 on. Words 2 to 6 mean something else in each.
//!
//! **Copies and lookups move 32-bit words**, whatever the dtype is: an item of 8 bytes is a last dimension
//! of two words. Of an `i64` position only the lower word is read; the runtime has checked on the CPU that
//! every position is in range, so the upper one is zero.
//!
//! Nothing here needs atomic operations: whatever is added to one item is added by one invocation.

use rspirv::spirv::Op;

use super::shader::{Shader, Ty, V};
use super::{INPUTS, LOCAL, PER_INPUT, positions};

pub struct Program {
    pub name: &'static str,
    pub code: Vec<u32>,
    /// Invocations per workgroup.
    pub local: u32,
    /// Rows and columns of the result that a workgroup computes (`product`).
    pub tile: u32,
}

/// In the order of the C side (`SCT_PLACE` ... in sct_tensor_impl.h).
pub fn all() -> Vec<Program> {
    let make = |name, code: Option<Vec<u32>>, tile| Program {
        name,
        code: code.unwrap_or_default(), // empty: the runtime uses the CPU, and a test fails
        local: if tile > 1 { SIDE * SIDE } else { LOCAL },
        tile,
    };
    vec![
        make("place", place(), 1),
        make("gather", gather(), 1),
        make("scatter", scatter(), 1),
        make("argmax", argmax(), 1),
        make("product", product(), TILE),
    ]
}

/// What the programs begin with: the buffers, and in `main` the positions of the operands.
struct Start {
    params: u32,
    buffers: Vec<u32>,
    /// Specialization constant 1: 0 copy, 1 the words are f32, 2 they are i32.
    mode: V,
    /// The number of this invocation.
    me: V,
    at: Vec<V>,
    after: u32,
}

/// `buffers` counts the result, which comes last; `operands` have an offset and strides.
fn start(s: &mut Shader, buffers: u32, operands: usize, variables: &mut [(u32, Ty)]) -> Start {
    let params = s.buffer(0, Ty::U32, true);
    let bound = (1..=buffers)
        .map(|i| s.buffer(i, Ty::U32, i < buffers))
        .collect();
    let dims = s.spec_constant(0, 1);
    let mode = s.spec_constant(1, 0);
    s.begin_main(LOCAL);
    let rest = s.local(Ty::U32);
    let offsets: Vec<u32> = (0..operands).map(|_| s.local(Ty::U32)).collect();
    for (v, t) in variables {
        *v = s.local(*t);
    }
    s.begin_body();
    let (base, own) = (s.param(params, 1), s.invocation());
    let me = s.bin(Op::IAdd, Ty::U32, own, base);
    let total = s.param(params, 0);
    let inside = s.bin(Op::ULessThan, Ty::Bool, me, total);
    let after = s.begin_if(inside);
    let at = positions(s, params, dims, me, rest, &offsets);
    Start {
        params,
        buffers: bound,
        mode,
        me,
        at,
        after,
    }
}

fn is(s: &mut Shader, mode: V, what: u32) -> V {
    let what = s.u32(what);
    s.bin(Op::IEqual, Ty::Bool, mode, what)
}

/// `from + step * i`.
fn along(s: &mut Shader, from: V, step: V, i: V) -> V {
    let far = s.mul(step, i);
    s.add(from, far)
}

/// The sum of two words that are f32 (mode 1) or i32.
fn sum(s: &mut Shader, mode: V, x: V, y: V) -> V {
    let (a, b) = (s.un(Op::Bitcast, Ty::F32, x), s.un(Op::Bitcast, Ty::F32, y));
    let float = s.add(a, b);
    let float = s.un(Op::Bitcast, Ty::U32, float);
    let whole = s.add(x, y);
    let is_float = is(s, mode, 1);
    s.select(is_float, float, whole)
}

/// `to[...] = from[...]`, or `+=`. Operands: from, to.
fn place() -> Option<Vec<u32>> {
    let mut s = Shader::new(false);
    let p = start(&mut s, 2, 2, &mut []);
    let x = s.read(p.buffers[0], Ty::U32, p.at[0]);
    let old = s.read(p.buffers[1], Ty::U32, p.at[1]);
    let added = sum(&mut s, p.mode, x, old);
    let copy = is(&mut s, p.mode, 0);
    let new = s.select(copy, x, added);
    s.write(p.buffers[1], p.at[1], new);
    s.end_if(p.after);
    s.finish()
}

/// `out[i] = a[i with index[i] along one dimension]`. Operands: a (its stride there is word 2, and 0 in
/// the table), index.
fn gather() -> Option<Vec<u32>> {
    let mut s = Shader::new(false);
    let p = start(&mut s, 3, 2, &mut []);
    let which = s.read(p.buffers[1], Ty::U32, p.at[1]);
    let step = s.param(p.params, 2);
    let at = along(&mut s, p.at[0], step, which);
    let x = s.read(p.buffers[0], Ty::U32, at);
    s.write(p.buffers[2], p.me, x);
    s.end_if(p.after);
    s.finish()
}

/// `out[i with index[i] along one dimension] += v[i]`. Several positions may be the same, but only along
/// that dimension: so one invocation does all of it, one after the other. Operands: index, v, out (without
/// that dimension). Word 2: how many; words 3 to 5: the strides of the three there.
fn scatter() -> Option<Vec<u32>> {
    let mut s = Shader::new(false);
    let mut j = [(0, Ty::U32)];
    let p = start(&mut s, 3, 3, &mut j);
    let count = s.param(p.params, 2);
    let steps = [3, 4, 5].map(|w| s.param(p.params, w));
    let (zero, one) = (s.u32(0), s.u32(1));
    let l = s.begin_loop(j[0].0, zero, count);
    let at = along(&mut s, p.at[0], steps[0], l.index);
    let which = s.read(p.buffers[0], Ty::U32, at);
    let at = along(&mut s, p.at[1], steps[1], l.index);
    let x = s.read(p.buffers[1], Ty::U32, at);
    let to = along(&mut s, p.at[2], steps[2], which);
    let old = s.read(p.buffers[2], Ty::U32, to);
    let new = sum(&mut s, p.mode, old, x);
    s.write(p.buffers[2], to, new);
    s.end_loop(l, one);
    s.end_if(p.after);
    s.finish()
}

/// The position of the first largest item along a dimension, as an i64. Operand: a (without that
/// dimension). Word 2: how many; word 3: its stride there.
fn argmax() -> Option<Vec<u32>> {
    let mut s = Shader::new(false);
    let mut vars = [(0, Ty::U32), (0, Ty::U32), (0, Ty::U32)];
    let p = start(&mut s, 2, 1, &mut vars);
    let [j, best, top] = vars.map(|v| v.0);
    let (count, step) = (s.param(p.params, 2), s.param(p.params, 3));
    let (zero, one, two) = (s.u32(0), s.u32(1), s.u32(2));
    let first = s.read(p.buffers[0], Ty::U32, p.at[0]);
    s.store(best, zero);
    s.store(top, first);
    let l = s.begin_loop(j, one, count);
    let at = along(&mut s, p.at[0], step, l.index);
    let x = s.read(p.buffers[0], Ty::U32, at);
    let (old, old_best) = (s.load(top, Ty::U32), s.load(best, Ty::U32));
    let [a, b] = [x, old].map(|v| s.un(Op::Bitcast, Ty::F32, v));
    let float = s.bin(Op::FOrdGreaterThan, Ty::Bool, a, b);
    let [a, b] = [x, old].map(|v| s.un(Op::Bitcast, Ty::I32, v));
    let whole = s.bin(Op::SGreaterThan, Ty::Bool, a, b);
    let is_float = is(&mut s, p.mode, 1);
    let better = s.select(is_float, float, whole);
    let (new, new_best) = (
        s.select(better, x, old),
        s.select(better, l.index, old_best),
    );
    s.store(top, new);
    s.store(best, new_best);
    s.end_loop(l, one);
    let at = s.mul(p.me, two);
    let high = s.add(at, one);
    let best = s.load(best, Ty::U32);
    s.write(p.buffers[1], at, best);
    s.write(p.buffers[1], high, zero);
    s.end_if(p.after);
    s.finish()
}

/// A workgroup of 8 x 8 invocations computes TILE x TILE items of the result, each of them 4 x 4.
const TILE: u32 = 32;
const SIDE: u32 = 8;
/// Columns of a (rows of b) that are in the shared memory at once.
const DEPTH: u32 = 32;

// Vulkan promises 16 KB of shared memory and 128 invocations in a workgroup, not more.
const _: () = assert!(2 * TILE * DEPTH * 4 <= 16384 && SIDE * SIDE <= 128);
const _: () = assert!(SIDE * 4 == TILE && (DEPTH * TILE / 4).is_multiple_of(SIDE * SIDE));

/// Matrix products: `out[batch, i, j] = sum over p of a[batch, i, p] * b[batch, p, j]`, for f32.
///
/// A workgroup reads a strip of `a` (TILE rows, DEPTH columns) and one of `b` into its shared memory, in the
/// order in which they are used; all of it computes with them; then come the next ones. Every item is read
/// from the slow memory once per workgroup instead of 32 times.
///
/// The shape in the table is that of the batch, with an offset and strides for a and b. Words 2 to 4 are m, k
/// and n; the four words after the table are the strides of a (row, column) and b (row, column).
fn product() -> Option<Vec<u32>> {
    let mut s = Shader::new(false);
    let params = s.buffer(0, Ty::U32, true);
    let (a, b) = (s.buffer(1, Ty::F32, true), s.buffer(2, Ty::F32, true));
    let out = s.buffer(3, Ty::F32, false);
    let dims = s.spec_constant(0, 1);
    // Four neighbouring rows of a, and four neighbouring columns of b, in one vector.
    const FOURS: u32 = TILE / 4;
    let strip = [(); 2].map(|()| s.shared(Ty::Vec4, DEPTH * FOURS));
    s.begin_main(SIDE * SIDE);
    let [rest, off_a, off_b, block, t] = [(); 5].map(|()| s.local(Ty::U32));
    let acc = [(); 4].map(|()| s.local(Ty::Vec4));
    s.begin_body();

    let (zero, one) = (s.u32(0), s.u32(1));
    let (tile, depth, local) = (s.u32(TILE), s.u32(DEPTH), s.u32(SIDE * SIDE));
    let (base, own) = (s.param(params, 1), s.invocation());
    let me = s.add(own, base);
    let q = s.bin(Op::UMod, Ty::U32, me, local);
    let group = s.bin(Op::UDiv, Ty::U32, me, local);
    let [m, k, n] = [2, 3, 4].map(|w| s.param(params, w));
    let after_table = INPUTS + 2 * PER_INPUT;
    let [a_row, a_col, b_row, b_col] = [0, 1, 2, 3].map(|i| s.param(params, after_table + i));
    // The workgroup's place: the batch, and the tile of the result.
    let up = |s: &mut Shader, x: V, by: V| {
        let more = s.sub(by, one);
        let x = s.add(x, more);
        s.bin(Op::UDiv, Ty::U32, x, by)
    };
    let (high, wide) = (up(&mut s, m, tile), up(&mut s, n, tile));
    let tiles = s.mul(high, wide);
    let batch = s.bin(Op::UDiv, Ty::U32, group, tiles);
    let number = s.bin(Op::UMod, Ty::U32, group, tiles);
    let row = s.bin(Op::UDiv, Ty::U32, number, wide);
    let column = s.bin(Op::UMod, Ty::U32, number, wide);
    let (row, column) = (s.mul(row, tile), s.mul(column, tile));
    let at = positions(&mut s, params, dims, batch, rest, &[off_a, off_b]);
    let nothing = s.f32(0.0);
    let nothing = s.vec4([nothing; 4]);
    for x in acc {
        s.store(x, nothing);
    }
    let side = s.u32(SIDE);
    let my_row = s.bin(Op::UDiv, Ty::U32, q, side);
    let my_column = s.bin(Op::UMod, Ty::U32, q, side);

    let blocks = up(&mut s, k, depth);
    let round = s.begin_loop(block, zero, blocks);
    let from = s.mul(round.index, depth);
    // Read this invocation's part of both strips. Past the edge of a matrix its last row is read again: that
    // belongs to items that are not written in the end.
    let fours = s.u32(FOURS);
    let parts = s.u32(DEPTH * FOURS / (SIDE * SIDE));
    let l = s.begin_loop(t, zero, parts);
    let entry = along(&mut s, q, local, l.index);
    let deep = s.bin(Op::UDiv, Ty::U32, entry, fours);
    let four = s.bin(Op::UMod, Ty::U32, entry, fours);
    let last = |s: &mut Shader, x: V, size: V| {
        let end = s.sub(size, one);
        let inside = s.bin(Op::ULessThan, Ty::Bool, x, size);
        s.select(inside, x, end)
    };
    let p = s.add(from, deep);
    let p = last(&mut s, p, k);
    for (buffer, strip, at, first, size, across, down) in [
        (a, strip[0], at[0], row, m, a_row, a_col),
        (b, strip[1], at[1], column, n, b_col, b_row),
    ] {
        let line = along(&mut s, at, down, p);
        let items = [0, 1, 2, 3].map(|i| {
            let (i, four_wide) = (s.u32(i), s.u32(4));
            let x = along(&mut s, first, four_wide, four);
            let x = s.add(x, i);
            let x = last(&mut s, x, size);
            let at = along(&mut s, line, across, x);
            s.read(buffer, Ty::F32, at)
        });
        let v = s.vec4(items);
        let to = s.shared_item(strip, Ty::Vec4, entry);
        s.store(to, v);
    }
    s.end_loop(l, one);
    s.barrier();

    let left = s.sub(k, from);
    let short = s.bin(Op::ULessThan, Ty::Bool, left, depth);
    let count = s.select(short, left, depth);
    let l = s.begin_loop(t, zero, count);
    let at_a = along(&mut s, my_row, fours, l.index);
    let at_b = along(&mut s, my_column, fours, l.index);
    let x = s.shared_item(strip[0], Ty::Vec4, at_a);
    let x = s.load(x, Ty::Vec4);
    let y = s.shared_item(strip[1], Ty::Vec4, at_b);
    let y = s.load(y, Ty::Vec4);
    for (i, sum) in acc.iter().enumerate() {
        let old = s.load(*sum, Ty::Vec4);
        let by = s.part(x, i as u32);
        let new = s.add_scaled(old, y, by);
        s.store(*sum, new);
    }
    s.end_loop(l, one);
    s.barrier(); // before the strips are overwritten
    s.end_loop(round, one);

    let four_wide = s.u32(4);
    let (i0, j0) = (
        along(&mut s, row, my_row, four_wide),
        along(&mut s, column, my_column, four_wide),
    );
    let items = s.mul(m, n);
    let matrix = s.mul(batch, items);
    for (i, sum) in acc.iter().enumerate() {
        let i = s.u32(i as u32);
        let i = s.add(i0, i);
        let inside = s.bin(Op::ULessThan, Ty::Bool, i, m);
        let after_row = s.begin_if(inside);
        let line = along(&mut s, matrix, i, n);
        let v = s.load(*sum, Ty::Vec4);
        for j in 0..4 {
            let x = s.part(v, j);
            let j = s.u32(j);
            let j = s.add(j0, j);
            let inside = s.bin(Op::ULessThan, Ty::Bool, j, n);
            let after = s.begin_if(inside);
            let at = s.add(line, j);
            s.write(out, at, x);
            s.end_if(after);
        }
        s.end_if(after_row);
    }
    s.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rspirv::binary::parse_words;
    use rspirv::dr::Loader;

    #[test]
    fn every_program_parses() {
        for p in all() {
            assert!(!p.code.is_empty(), "{} could not be written", p.name);
            let mut loader = Loader::new();
            parse_words(&p.code, &mut loader).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        }
    }
}
