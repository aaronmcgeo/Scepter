# Study note: SIMD vectors and aliasing (P45-M1)

**How it works.** `vec[f32, 8]` is eight floats in one value. The runtime declares it twice: as a plain
array (so it can be stored anywhere) and as the C compiler's own vector type (so arithmetic on it becomes
one instruction). `SCT_DEFINE_VEC` in `runtime/scepter_rt.h` writes both, plus the operations, for every
vector type a program uses.

**Key ideas**

- *One instruction, many numbers*: `a * b` on `vec[f32, 8]` is one `vmulps`. The limit is usually memory,
  not arithmetic, which is why fusion (docs/vizier.md) matters just as much.
- *Masks instead of branches*: a lane cannot branch on its own, so a comparison gives all-ones or zero per
  lane and `select` picks. In C: `r[i] = m[i] ? a[i] : b[i]`, but without a jump.
- *One rounding*: `fma(a, b, c)` keeps the digits that `a * b` would lose before adding `c`. The test
  `tests/native/09_vec_extended.scep` shows the two differ.
- *Proof before speed*: a loop that writes `out[i]` and reads `a[i]` can only be vectorized once the
  compiler knows the two are different lists. Scepter checks that once, in a guard before the loop, and
  keeps a plain copy of the loop for when they are the same.

**Three things to try**

1. In `tests/native/09_vec_extended.scep`, replace `fma(x, y, z)` with `x * y + z` and compare the output.
2. Run `python tools/alias_test.py`, then edit `compiler/scepter-vizier/src/loops.rs` to stop proving
   anything, and run it again.
3. Write a dot product with `vec[f32, 8]` and compare its time with a plain `for` loop over a list.
