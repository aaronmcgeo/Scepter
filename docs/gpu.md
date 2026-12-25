# GPU

Scepter computes tensors on GPUs through **Vulkan**. It runs on GPUs of every vendor, and it needs the
graphics driver and nothing else: no SDK, no CUDA.

```python
import orb


def main():
    gpu = orb.device("gpu")  # "auto": the GPU if there is one; "cpu"
    x = orb.randn(1, 1000, 1000).to(gpu)
    y = (x * 2.0 + 1.0).tanh()  # computed on the GPU
    print(y.mean().item())
```

`scepter run file.scep --gpu-report` says at the end what the GPU did:

```text
GPU: Intel(R) UHD Graphics (shared memory)
  8 operations in 8 dispatches, 2 batches, 5 barriers
  the CPU waited 2 times
  moved between CPU and GPU: 1444800 bytes without a copy, 0 bytes copied
  0 operations stayed on the CPU
```

**State (P45-M4).** Everything in Orb runs on the GPU for `f32`, with every kind of view and broadcasting, and so do
the gradients: a training step of a small GPT leaves nothing to the CPU. Kernels and reductions also run for
`i32` and `i64`, copies and lookups for every dtype. On the CPU, in the same memory: kernels and matrix products of
`f64`, divisions of whole numbers, `argmax` and adding by position (`scatter_add`) for `i64`, and everything that
makes numbers from nothing (`randn`, `arange`, files).

**The fused kernels for transformers are CPU-only for now.** On the CPU, attention, `LayerNorm` and linear layers with a
bias are one operation each ([vizier.md](vizier.md)); that is where the CPU got 40% faster in v0.4.0. On the GPU the same
functions are still built from products, sums and reductions, one pass over the memory for each. The results are the
same, the speed is not. Only GELU is one operation on both.

**So do not expect the GPU to be faster on a small laptop.** On the one this was written on, the GPU is slower than the
CPU for everything but the largest matrix products (see Measurements).

## Choosing a device

`orb.device("gpu")` takes the GPU that is part of the processor if there is one, because that is what this back
end is made for. The environment variable `SCEPTER_GPU` chooses:

| `SCEPTER_GPU` | |
| --- | --- |
| `off` | no GPU |
| `0`, `1` ... | the device with this number (`vulkaninfo --summary` lists them) |
| `intel`, `rtx` ... | the first one with this in its name |

A software driver such as Mesa's llvmpipe is used only when it is named. The device needs Vulkan 1.2 and has to
treat NaN and infinity as the CPU does.

A model moves with its parameters, as in the examples:

```python
moved: list[Tensor[f32, *S]] = []
for p in orb.parameters(m):
    moved.append(p.to(gpu))
orb.set_parameters(m, moved)
```

What an optimizer remembers is on the device of the parameters.

## What if something is not possible?

| | |
| --- | --- |
| no driver, no GPU | a warning, everything runs on the CPU |
| `f64` | those operations run on the CPU: many GPUs do not have `f64` |
| the driver rejects a kernel | a warning, that kernel runs on the CPU |
| the GPU's memory is full | a warning, what does not fit is in the CPU's memory and computed there |
| the GPU stops while it computes | **an error (exit code 70)**: results are lost, and going on would give wrong numbers |

## How it works

### Kernels

Vizier fuses a chain of operations into one kernel (docs/vizier.md). For the CPU that becomes a C loop. If the
program calls `orb.device`, the same kernel also becomes two compute shaders in SPIR-V, the format that Vulkan
drivers read ([gpu.rs](../compiler/scepter-vizier/src/gpu.rs), with the crate `rspirv`):

- `map`: one invocation computes one item;
- `reduce`: one invocation folds up to 256 items. Larger reductions take several passes, each 256 times smaller.
  Adding in such a tree also keeps rounding errors small.

**Five shaders come from no kernel** ([programs.rs](../compiler/scepter-vizier/src/gpu/programs.rs)):

- `place` writes or adds a tensor into a part of another one: copies, `concat`, `stack`, `x[i] = v`, and the gradient
  of a slice;
- `gather` reads by position: `take`, `gather`, embeddings;
- `scatter` adds by position, which is the gradient of those. One invocation does everything that may meet in the
  same item, so nothing is lost without atomic operations, and the result is the same in every run;
- `argmax`;
- `product`, the matrix product. A workgroup of 64 computes 32 x 32 items. It copies 32 columns of `a` and 32 rows of
  `b` at a time into the memory that the workgroup shares, so each item is read once from the slow memory and used
  32 times.

The first three move 32-bit words, so one shader serves every dtype. **Positions are checked on the CPU** before the
work is recorded, because a shader cannot stop the program: a wrong one is the same E0502 as on the CPU. That
waits for the GPU if the GPU computed the positions.

A shader finds its items through a table of sizes and strides, so one shader serves every shape. Neighbouring
dimensions are joined where possible, and the number of dimensions is fixed when the driver compiles the
shader, so a plain array costs no arithmetic for shapes.

**The functions are our own.** Vulkan has `sin` and `exp`, but promises for `sin` only an error below 0.0005.
[math.rs](../compiler/scepter-vizier/src/gpu/math.rs) has the polynomials of the CPU
(`runtime/tensor/sct_kmath.h`). Two differ:

- `sin` and `cos` are as good as on the CPU up to about |x| = 10,000 and get worse beyond.
- `x ** y` for an exponent that is not a small constant: a relative error up to about 0.00001.

Numbers closer to zero than 10^-38 may be taken for zero.

### Memory: nothing is copied

From the first `orb.device("gpu")` on, every new tensor is in memory that both sides see. `x.to(gpu)` makes a
second tensor object for the same buffer. Tensors that were made before, or when the GPU's memory was full, are
copied once; the report counts that.

Changing a tensor in place (`x[i] = v`) copies it first if the other device still has it, so the two never
influence each other.

Discrete GPUs work the same way, through memory of the computer that the GPU can reach. That is correct but
slow: a copy in the card's own memory (staging) is **not there yet**, and no discrete GPU has been tried.

### Order

Operations are recorded and submitted in batches of up to 32, so the CPU goes on while the GPU computes. Every
buffer remembers the last batch that uses it:

- When the CPU needs a buffer, it waits for exactly that batch.
- Within a batch there is a barrier only in front of an operation that needs an earlier result, or overwrites
  what an earlier one reads.
- At the end of a batch there is a barrier for the CPU and for the next batch: a GPU may start a batch before the
  one in front of it is done.
- Reading a tensor on the CPU waits only for the last operation that writes it.
- A buffer that was given back can be used again by the GPU at once, and by the CPU as soon as its batch is done.

**Long work is cut into parts.** Windows resets a GPU that does not answer for two seconds, and the screen stands
still while a program keeps it busy. A dispatch does at most about 4 billion multiplications and a batch about 8,
which is less than a tenth of a second here.

### Cache

The compiled shaders are kept in the folder `gpu` of the [cache](compiler-architecture.md), one file per GPU and driver version. The first run of a
program takes longer; delete the folder whenever you like.

## Tests

`python tasks.py gpu-test` (part of `check` on Windows; CI runs it on Linux with lavapipe):

- `spirv-val`, the validator of the SPIR-V project, accepts every shader the compiler can write (where it is
  installed);
- `tests/gpu/01_functions.scep`: 23 functions on a million numbers each, from their whole range;
- `02_shapes.scep`: reductions at every size where the number of passes changes, views, broadcasting in six
  dimensions, five million items;
- `03_order.scep`: CPU and GPU take turns on the same memory;
- `04_steps.scep`: 200 training steps with flat memory and no leaks;
- `05_products.scep`: 80 sizes around the tiles of 32, turned and cut matrices, batches, vectors, gradients;
- `06_lookups.scep`: embeddings, `gather`, 63,000 additions onto three rows, joins, writes, sums of `i64` that wrap;
- `07_train.scep`: a small GPT, 200 steps on both devices; the losses stay together and the memory stays flat;
- products and reductions again, cut into parts a thousand times smaller;
- without a GPU, and with one that has only 16 or 3 MB, the results are the same;
- the comparison with PyTorch: 224 operations and gradients, and the 61 tensors of a small GPT.

Each program also has to run a minimum of operations on the GPU, and leave nothing to the CPU that has a shader. The
comparisons with PyTorch check that too ([gpu_report.py](../tools/gpu_report.py)). They did not at first, and it
mattered: until P45-M4 `orb.set_parameters` moved a model back to the CPU, so its "GPU" test ran there.

Measured on 2026-12-23: the largest error against the CPU was 0.0000023 for the functions and 0.000021 for the
sums on an Intel UHD Graphics (i3-1215U, driver 101.7088), and 0.000048 and 0.000021 on llvmpipe (LLVM 20.1). For
matrix products of 700 x 900 x 1100 it was 0.000065 and 0.000077, and for the losses of 200 training steps 0.0000014.

## Measurements

A training step of the small GPT takes 197 ms on the GPU and 151 ms on the CPU with 6 threads, inference 70 and 44 ms
([RESULTS-phase4_5.md](../bench/RESULTS-phase4_5.md)).

i3-1215U, 2026-12-23, one matrix product of two n x n matrices including the wait for the result; the best of 12, so
only good for a rough picture. The benchmarks proper come with P45-M9.

| n | CPU, ms | GPU, ms |
| --- | --- | --- |
| 256 | 0.44 | 0.60 |
| 512 | 1.11 | 2.25 |
| 1024 | 5.92 | 7.92 |
| 2048 | 50.2 | 68.7 |

Tiles of 64 x 64 were 4 to 15% faster at 1024 and 2048 and mixed below. They need 256 invocations in a workgroup, and
Vulkan promises 128, so the tiles stayed at 32 x 32.

## Files

| | |
| --- | --- |
| `compiler/scepter-vizier/src/gpu.rs`, `gpu/` | kernels to SPIR-V |
| `runtime/gpu/sct_gpu.c` | device, memory, batches, pipelines |
| `runtime/third_party/vulkan/` | the headers of the API |
| `tools/gpu_test.py`, `tests/gpu/` | tests |

Programs that never call `orb.device` are built without any of it.
