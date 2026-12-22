# Study note: shapes and tensors (P4-M2, P4-M3)

**How it works.** The checker carries a list of sizes with every tensor type. Each operation has a rule that
turns the shapes of its inputs into the shape of its result (`scepter-sema/src/shapes.rs`). After checking,
shapes are thrown away: the program has one version of each function for all sizes, and looks at a shape only
where the checker could not be sure.

**Key ideas**

- *Unification*: calling `f(x: [B, N], w: [N, M])` with `[32, 784]` and `[784, 10]` finds B, N and M by
  matching. The second `N` must agree with the first.
- *Strides*: a tensor is a pointer plus "how far to the next item" per dimension. `transpose` only swaps two
  strides. In C terms: `a[i * s0 + j * s1]`.
- *Copy on write*: `b = a` counts one more owner. A write first asks "am I the only one?" and copies if not.

**Three things to try**

1. In `shapes.rs`, let `matmul` name the wrong dimension in its message, then look at `tests/shapes.rs`.
2. Add a primitive `square` (checker rule, reference code in `sct_tensor.c`, kernel code).
3. Print `orb.memory(0)` before and after `y = x.transpose(0, 1)`. Why does it hardly change?
