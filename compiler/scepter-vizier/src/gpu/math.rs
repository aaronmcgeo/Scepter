//! The f32 functions of `runtime/tensor/sct_kmath.h`, written with SPIR-V instructions.
//!
//! Vulkan has `exp`, `sin` and the others built in, but promises little about them: `sin` may be off by
//! 0.0005, and every driver has its own. With the polynomials of the CPU the results agree, on every GPU.
//! Polynomials: Cephes (S. L. Moshier).

use rspirv::spirv::Op;

use super::shader::{Shader, Ty, V};

/// Instructions of GLSL.std.450 that are exact, or correct to about the last digit.
const ROUND_EVEN: u32 = 2;
const FABS: u32 = 4;
const FLOOR: u32 = 8;
const SQRT: u32 = 31;

pub fn abs(s: &mut Shader, x: V) -> V {
    s.glsl(FABS, x)
}

pub fn floor(s: &mut Shader, x: V) -> V {
    s.glsl(FLOOR, x)
}

pub fn sqrt(s: &mut Shader, x: V) -> V {
    s.glsl(SQRT, x)
}

/// `((c0 * x + c1) * x + c2) ...`
fn poly(s: &mut Shader, x: V, coefficients: &[f32]) -> V {
    let mut y = s.f32(coefficients[0]);
    for c in &coefficients[1..] {
        let c = s.f32(*c);
        let t = s.mul(y, x);
        y = s.add(t, c);
    }
    y
}

fn scale(s: &mut Shader, x: V, by: f32) -> V {
    let by = s.f32(by);
    s.mul(x, by)
}

fn plus(s: &mut Shader, x: V, c: f32) -> V {
    let c = s.f32(c);
    s.add(x, c)
}

fn below(s: &mut Shader, x: V, limit: f32) -> V {
    let limit = s.f32(limit);
    s.bin(Op::FOrdLessThan, Ty::Bool, x, limit)
}

/// `y`, or `x` where x is not a number.
fn keep_nan(s: &mut Shader, x: V, y: V) -> V {
    let nan = s.bin(Op::FUnordNotEqual, Ty::Bool, x, x);
    s.select(nan, x, y)
}

/// `y` with the sign of `x`.
fn with_sign(s: &mut Shader, x: V, y: V) -> V {
    let minus = s.un(Op::FNegate, Ty::F32, y);
    let negative = below(s, x, 0.0);
    s.select(negative, minus, y)
}

/// `x - k * c`, step by step: the parts of a constant with more digits than a float has.
fn minus_parts(s: &mut Shader, x: V, k: V, parts: &[f32]) -> V {
    let mut r = x;
    for c in parts {
        let t = scale(s, k, *c);
        let t = s.exact(t);
        let d = s.sub(r, t);
        r = s.exact(d);
    }
    r
}

/// `2^n` for a whole number from -126 to 127.
fn power_of_two(s: &mut Shader, n: V) -> V {
    let (bias, shift) = (s.i32(127), s.i32(23));
    let e = s.add(n, bias);
    let bits = s.bin(Op::ShiftLeftLogical, Ty::I32, e, shift);
    s.un(Op::Bitcast, Ty::F32, bits)
}

pub fn exp(s: &mut Shader, x: V) -> V {
    let (low, high) = (s.f32(-104.0), s.f32(89.0));
    let small = s.bin(Op::FOrdLessThan, Ty::Bool, x, low);
    let large = s.bin(Op::FOrdGreaterThan, Ty::Bool, x, high);
    let c = s.select(large, high, x);
    let c = s.select(small, low, c);
    let k = scale(s, c, std::f32::consts::LOG2_E);
    let k = s.glsl(ROUND_EVEN, k);
    let r = minus_parts(s, c, k, &[0.693_359_4, -2.121_944_4e-4]);
    let y = poly(
        s,
        r,
        &[
            1.987_569_1e-4,
            1.398_199_9e-3,
            8.333_452e-3,
            4.166_579_6e-2,
            1.666_666_5e-1,
            5e-1,
        ],
    );
    let z = s.mul(r, r);
    let y = s.mul(y, z);
    let y = s.add(y, r);
    let y = plus(s, y, 1.0);
    // In two factors, because 2^-150 and 2^128 are not floats.
    let n = s.convert(k, Ty::I32);
    let one = s.i32(1);
    let half = s.bin(Op::ShiftRightArithmetic, Ty::I32, n, one);
    let other = s.sub(n, half);
    let (a, b) = (power_of_two(s, half), power_of_two(s, other));
    let y = s.mul(y, a);
    let y = s.mul(y, b);
    keep_nan(s, x, y)
}

pub fn log(s: &mut Shader, x: V) -> V {
    let tiny = below(s, x, f32::MIN_POSITIVE);
    let grown = scale(s, x, 8_388_608.0);
    let m = s.select(tiny, grown, x);
    // m = 2^n * (1 + f), with 1 + f between sqrt(1/2) and sqrt(2).
    let bits = s.un(Op::Bitcast, Ty::I32, m);
    let (middle, shift) = (s.i32(0x3f35_04f3), s.i32(23));
    let i = s.sub(bits, middle);
    let n = s.bin(Op::ShiftRightArithmetic, Ty::I32, i, shift);
    let e = s.convert(n, Ty::F32);
    let (more, none) = (s.f32(23.0), s.f32(0.0));
    let less = s.select(tiny, more, none);
    let e = s.sub(e, less);
    let exponent = s.bin(Op::ShiftLeftLogical, Ty::I32, n, shift);
    let rest = s.sub(bits, exponent);
    let f = s.un(Op::Bitcast, Ty::F32, rest);
    let f = plus(s, f, -1.0);
    let y = poly(
        s,
        f,
        &[
            7.037_683_6e-2,
            -1.151_461e-1,
            0.116_769_984,
            -1.242_014_1e-1,
            1.424_932_3e-1,
            -1.666_805_7e-1,
            2.000_071_4e-1,
            -2.499_999_4e-1,
            3.333_333e-1,
        ],
    );
    let z = s.mul(f, f);
    let y = s.mul(y, f);
    let y = s.mul(y, z);
    let t = scale(s, e, -2.121_944_4e-4);
    let y = s.add(y, t);
    let t = scale(s, z, -0.5);
    let y = s.add(y, t);
    let y = s.add(f, y);
    let t = scale(s, e, 0.693_359_4);
    let y = s.add(y, t);
    // The ends: infinity, zero, and what has no logarithm.
    let (inf, minus_inf) = (s.f32(f32::INFINITY), s.f32(f32::NEG_INFINITY));
    let is_inf = s.bin(Op::FOrdEqual, Ty::Bool, x, inf);
    let y = s.select(is_inf, inf, y);
    let is_zero = s.bin(Op::FOrdEqual, Ty::Bool, x, none);
    let y = s.select(is_zero, minus_inf, y);
    let negative = below(s, x, 0.0);
    let nan = s.f32(f32::NAN);
    let y = s.select(negative, nan, y);
    keep_nan(s, x, y)
}

pub fn tanh(s: &mut Shader, x: V) -> V {
    let (a, z) = (abs(s, x), s.mul(x, x));
    let p = poly(
        s,
        z,
        &[
            -5.704_988_7e-3,
            0.020_639_088,
            -5.373_971_5e-2,
            1.333_144_2e-1,
            -3.333_328e-1,
        ],
    );
    let t = s.mul(p, z);
    let t = s.mul(t, x);
    let small = s.add(t, x);
    let twenty = s.f32(20.0);
    let far = s.bin(Op::FOrdGreaterThan, Ty::Bool, a, twenty);
    let c = s.select(far, twenty, a);
    let twice = scale(s, c, 2.0);
    let e = exp(s, twice);
    let e = plus(s, e, 1.0);
    let two = s.f32(2.0);
    let q = s.div(two, e);
    let one = s.f32(1.0);
    let big = s.sub(one, q);
    let big = with_sign(s, x, big);
    let near = below(s, a, 0.625);
    let y = s.select(near, small, big);
    keep_nan(s, x, y)
}

/// `sin(x + q * pi/2)`. The CPU reduces x with f64; here pi/2 is taken off in three parts, which is as good
/// up to about |x| = 10,000 and gets worse beyond (docs/gpu.md).
pub fn sincos(s: &mut Shader, x: V, q: i32) -> V {
    let k = scale(s, x, std::f32::consts::FRAC_2_PI);
    let k = s.glsl(ROUND_EVEN, k);
    let r = minus_parts(s, x, k, &[1.570_312_5, 4.837_513e-4, 7.549_79e-8]);
    let z = s.mul(r, r);
    let (whole, q) = (s.convert(k, Ty::I32), s.i32(q));
    let quarter = s.add(whole, q);
    let p = poly(s, z, &[-1.951_529_6e-4, 8.332_161e-3, -1.666_665_5e-1]);
    let t = s.mul(p, z);
    let t = s.mul(t, r);
    let sine = s.add(t, r);
    let p = poly(s, z, &[2.443_315_7e-5, -1.388_731_6e-3, 4.166_664_6e-2]);
    let t = s.mul(p, z);
    let t = s.mul(t, z);
    let h = scale(s, z, -0.5);
    let t = s.add(t, h);
    let cosine = plus(s, t, 1.0);
    let (one, two, none) = (s.i32(1), s.i32(2), s.i32(0));
    let odd = s.bin(Op::BitwiseAnd, Ty::I32, quarter, one);
    let odd = s.bin(Op::INotEqual, Ty::Bool, odd, none);
    let y = s.select(odd, cosine, sine);
    let flip = s.bin(Op::BitwiseAnd, Ty::I32, quarter, two);
    let flip = s.bin(Op::INotEqual, Ty::Bool, flip, none);
    let minus = s.un(Op::FNegate, Ty::F32, y);
    s.select(flip, minus, y)
}

#[allow(clippy::approx_constant)] // the last digit of 2/sqrt(pi) is off on purpose, as on the CPU
pub fn erf(s: &mut Shader, x: V) -> V {
    let (a, z) = (abs(s, x), s.mul(x, x));
    let small = poly(
        s,
        z,
        &[
            7.853_861_4e-5,
            -8.010_193_7e-4,
            5.188_327_7e-3,
            -0.026_853_813,
            0.112_835_854,
            -3.761_262_6e-1,
            1.128_379_1,
        ],
    );
    let small = s.mul(small, x);
    let (one, ten) = (s.f32(1.0), s.f32(10.0));
    let near = s.bin(Op::FOrdLessThan, Ty::Bool, a, one);
    let far = s.bin(Op::FOrdGreaterThan, Ty::Bool, a, ten);
    let b = s.select(far, ten, a);
    let b = s.select(near, one, b);
    let q = s.div(one, b);
    let y = s.mul(q, q);
    let p = poly(
        s,
        y,
        &[
            2.326_82e-2,
            -1.387_039_4e-1,
            3.687_424_6e-1,
            -5.824_733e-1,
            6.210_004_7e-1,
            -4.944_515_3e-1,
            3.404_88e-1,
            -2.741_127e-1,
            5.638_259_6e-1,
        ],
    );
    let r = poly(
        s,
        y,
        &[
            -1.047_766_4e1,
            1.297_72e1,
            -7.495_518_7,
            2.921_019,
            -1.015_265_2,
            4.218_463_3e-1,
            -2.820_767_4e-1,
            5.641_895e-1,
        ],
    );
    let under = below(s, b, 2.0);
    let tail = s.select(under, p, r);
    let square = s.mul(b, b);
    let minus = s.un(Op::FNegate, Ty::F32, square);
    let e = exp(s, minus);
    let t = s.mul(e, q);
    let t = s.mul(t, tail);
    let big = s.sub(one, t);
    let big = with_sign(s, x, big);
    let v = s.select(near, small, big);
    keep_nan(s, x, v)
}

/// `x ** y` as `exp(y * log(|x|))`. The CPU computes it with f64; here the relative error grows with the
/// size of the exponent, to about 0.00001 where the result nears the largest floats.
pub fn pow(s: &mut Shader, x: V, y: V) -> V {
    let a = abs(s, x);
    let l = log(s, a);
    let t = s.mul(y, l);
    let r = exp(s, t);
    // A negative base: only whole exponents have a result, and an odd one turns the sign.
    let whole = floor(s, y);
    let is_whole = s.bin(Op::FOrdEqual, Ty::Bool, whole, y);
    let half = scale(s, y, 0.5);
    let half_down = floor(s, half);
    let odd = s.bin(Op::FUnordNotEqual, Ty::Bool, half_down, half);
    let minus = s.un(Op::FNegate, Ty::F32, r);
    let nan = s.f32(f32::NAN);
    let turned = s.select(odd, minus, r);
    let turned = s.select(is_whole, turned, nan);
    let negative = below(s, x, 0.0);
    let r = s.select(negative, turned, r);
    // x ** 0 is 1, also for zero and NaN.
    let (one, none) = (s.f32(1.0), s.f32(0.0));
    let is_zero = s.bin(Op::FOrdEqual, Ty::Bool, y, none);
    s.select(is_zero, one, r)
}
