# Vizier, the optimizer

Vizier is everything between Scepter's front end and its back ends: the crate `compiler/scepter-vizier/`.
It reads and writes SIR, the compiler's intermediate form (`--dump-sir` prints it).

| Order | Pass | File | What it does |
| --- | --- | --- | --- |
| 1 | simplify | `simplify.rs` | computes constants, joins blocks, removes dead code |
| 2 | grad | `ad.rs`, `ad/rules.rs` | writes the functions that `grad` asks for (docs/grad.md) |
| | profile | `profile.rs` | gives every block a counter, and reads what was counted the last time ([profiles.md](profiles.md)) |
| 3 | inline | `inline.rs` | puts short tensor functions into their callers, empties unused library functions |
| 4 | fuse | `fuse.rs` | joins tensor operations into kernels |
| 5 | reference counting | `rc.rs`, `rc_opt.rs` | counts references, then removes most counting (docs/memory-model.md) |
| 6 | loops | `loops.rs` | moves bounds checks in front of loops, proves that buffers do not overlap |

The validator of `scepter-ir` runs between the stages. A pass that breaks the program is reported as an
internal error with the name of the stage, not as strange C code.

## Fusion

`((x - y) * (x - y)).mean()` is three operations. Done one after the other, each walks over the data and
two of them fill a new tensor. Fused, it is one loop that reads `x` and `y` and adds up.

An operation joins the one that uses its result if that is the only use, both are in the same block, and
nothing in between changes its inputs. A costly function (`exp`, `tanh` ...) on a small tensor stays alone
when it would be repeated for every row of a larger one. A kernel has at most seven tensor inputs.

If an operand is not needed afterwards and nobody else holds it, its memory takes the result.

The back end writes each kernel as a C loop in `kernels.c`; `scepter emit-c` shows it at the end. If the program
chooses a device, the kernel is there a second time, as compute shaders for the GPU ([gpu.md](gpu.md)).

One thing to know: when shapes behind `?` do not fit, the error points at the last operation of the kernel,
not always at the one where the shapes clash.

## Fused by hand: the operations of a transformer

Fusion joins operations that work item by item. It cannot join a matrix product with what comes after it, and that is
what a transformer consists of. So a few combinations are operations of the runtime, written by hand (the end of
`runtime/tensor/sct_kernels.c`). `orb` uses them on the CPU:

| In Orb | Operation | What it saves |
| --- | --- | --- |
| `orb.attention`, from 4 heads on | `_attention` | One head per task, 48 rows at a time: the scores stay in the cache, and what the causal mask hides is not computed |
| `nn.LayerNorm` | `_layer_norm` | Mean, variance and result in one go over each row |
| `nn.Linear` with a bias | `_linear` | The bias is added to a piece of the product while that is in the cache |
| `orb.llm`, attention over the text so far | `_attend` | Reads keys and values where they are, for a few new positions; several heads share them without copies |
| `orb.llm`, products with weights of a file | `_project`, `_rows` | The weights stay packed, so less has to come from the memory ([quantization.md](quantization.md)) |
| `orb.llm`, everything that works on one input | `_project_normed`, `_project_gated` | RMSNorm, or silu(a) * b, then up to four matrices: normed once, rounded once, one loop |
| `orb.llm`, feed-forward parts of which only a piece is computed | `_experts`, `_silent` | Weights that would be multiplied with zero are not read ([sparse.md](llm/sparse.md)) |
| `orb.llm`, positions | `_turn` | Turns pairs of numbers in one pass instead of six |
| `orb.gelu` | `_gelu` | Its gradient is one kernel; also on the GPU |

`ad/rules.rs` has their gradients, except for those of `orb.llm` (E0421): they are for using a model, not for training it. The way back through a `LayerNorm` has a gradient itself, so `grad` of a `grad` goes
through it; through attention and matrix products it does not (E0421). On the GPU the first three are built from smaller
operations ([gpu.md](gpu.md)). The names with an underscore are not for programs: they may change.

## `--vizier-report`

```text
> scepter check --vizier-report file.scep
  loss
    reference counting: 22 dup/drop -> 3
    kernel of 1 operation(s): add(a, b)
    kernel of 3 operation(s): mul(sub(a, b), sub(a, b)) then mean()
```

## Turning passes off

`--no-fuse` runs each tensor operation alone, with the plain reference code. `--no-rc-opt` keeps all
reference counting. Results must not change, and the tests check that.

## Adding a pass

1. Write `pub fn my_pass(program: &mut Program)` in a file of its own.
2. Call it in `run` (`lib.rs`), followed by `check(program, "my pass")?`.
3. If it adds a kind of instruction, teach `uses` and `def` (`scepter-ir/src/validate.rs`) about it: every
   other pass relies on them.
4. Add a snapshot test, and a program in `tests/` that would give a wrong answer if the pass were wrong.
