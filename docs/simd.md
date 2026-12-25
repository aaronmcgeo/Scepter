# SIMD vectors and the aliasing proof

A processor can add eight pairs of numbers in one instruction. Scepter reaches that in two ways: you write
vectors yourself with `vec[T, N]`, or the compiler finds them in your loops, which it can only do once it
knows that two lists do not share memory.

## `vec[T, N]`

`N` lanes of `T`, where `T` is `f32`, `f64`, `i32` or `i64` and `N` is 2, 4, 8 or 16. A vector is a plain
value: it can live in a variable, a struct field or a list.

```python
def clamped_scale(x: list[f32], k: f32) -> f32:
    total: vec[f32, 8] = vec_fill(0.0)
    zero: vec[f32, 8] = vec_fill(0.0)
    i = 0
    while i + 8 <= len(x):
        v: vec[f32, 8] = vec_load(x, i)
        total = fma(select(v < zero, zero, v), vec_fill(k), total)
        i += 8
    return total.sum()
```

| | |
| --- | --- |
| `vec_load(xs, i)` | lanes from `xs[i]` on; E0502 if they are not all there |
| `vec_store(xs, i, v)`, `v[i]` | write the lanes to a list, read one lane |
| `vec_fill(x)` | every lane the same; the type comes from where the value goes (E0406) |
| `+ - * /`, `& \| ^` | lane by lane; a number fills all lanes. No `/` on whole numbers (E0407) |
| `fma(a, b, c)` | `a * b + c` with one rounding instead of two, on float lanes |
| `a < b` and friends | a **mask**: whole-number lanes of the same width, all ones or zero (DQ-66) |
| `select(mask, a, b)` | `a` where the mask is not zero, `b` elsewhere |
| `v.sum()`, `v.max()`, `v.min()` | one number; a NaN lane wins in `max` and `min` |

Dividing a float lane by zero gives inf or nan in that lane, not an error. Whole-number lanes wrap, like
`--release` arithmetic.

### How it is lowered

| Target | What a vector becomes |
| --- | --- |
| x86-64 with AVX2 | 256-bit registers; `fma` becomes one `vfmadd` instruction |
| Other x86-64, ARM64 (NEON) | whatever the C compiler's own vector types map to |
| any x86-64, built with `--portable` | two 128-bit registers for `vec[f32, 8]`: only the kernels of tensors are chosen at run time (docs/tuning.md) |
| Anything else | a loop over the lanes, with the same results |

Both back ends go through the C compiler's vector extensions (`runtime/scepter_rt.h`,
`SCT_DEFINE_VEC`). The lanes are not reordered, so a program prints the same numbers everywhere.

## The aliasing proof

A loop like this one reads ten lists and writes two:

```python
def mix(a: list[f64], ..., out: list[f64], alt: list[f64]):
    for i in range(len(out)):
        out[i] = a[i] + b[i] + ...
        alt[i] = a[i] - b[i] - ...
```

Writing `out[i]` could change what `a[i]` reads next, if they are the same list. A compiler may check that
at run time, but with twelve pointers it gives up and keeps the loop scalar.

So Scepter proves it instead. Before the loop, one guard (`Inst::LoopGuard`) checks that every index stays
in range **and** that the lists being written are not the same object as the others. If the guard holds, a
copy of the loop runs with that knowledge; if not, the ordinary checked loop runs. Nothing is assumed: when
two lists really are the same, the slow path keeps the meaning right
(`tests/memory/27_aliased_lists.scep`, `tests/par/14_same_list_twice.scep`).

What the back ends then say:

- **C:** the fast copy is a function whose list buffers are `restrict` parameters.
  `static inline int sct_f_mix_loop0(sct_l_f64 *a_0, ..., const double *restrict sct_buf0, ...)`
- **LLVM:** every access carries `!alias.scope` and `!noalias` (22 lines of them in `mix`).

`python tools/alias_test.py` compiles that loop twice, as it is and with the metadata stripped out, and
requires vector arithmetic in the first and none in the second:

```text
alias_test: vector additions with the proof 9, without it 0
```

Nine vector additions against zero: the proof is the only reason this loop vectorizes.

`scepter check --vizier-report file.scep` reports what was proved:

```text
  mix
    1 loop(s) with the bounds checks hoisted in front
    12 buffer(s) proven not to overlap
```

Tensor buffers are a separate matter: a fused kernel may write its result into the memory of an operand it
was told is dead (`sct_t_kernel`, the `reuse` bits), so the loop asserts only what the runtime guarantees,
which is that lane `i` reads lane `i`.
