# Phase 4 design notes

How tensors, gradients, Orb and the GPU back end fit together. Working notes; the finished parts move to
docs/tensors.md, docs/grad.md, docs/vizier.md and docs/gpu.md.

## Shapes are erased

Shapes live in the checker only. The lowering replaces every tensor type by `Tensor[dtype]`, and one
compiled function serves all shapes. Run-time checks (E0511) sit at function entry for parameters
(fixed sizes, and names that occur more than once), at declarations and at `return`.

## Primitives

The checker knows a table of primitives (crate scepter-sema, `shapes.rs`): each has a shape rule. They
are called as `orb.name(x, ...)` or `x.name(...)`. Everything else in Orb is Scepter code over them.
SIR has one instruction for all: `Tensor { dst, op, args }`.

## Running them

`runtime/tensor/sct_tensor.c`: tensor objects (header, shape, strides, offset, storage), storages (one
buffer, reference-counted, from a size-class pool), a scalar reference implementation of every
primitive, and the fast paths. It is a runtime object of its own, compiled with optimization in debug
builds too, and linked only into programs that use tensors.

Vizier fuses chains of elementwise primitives (and a reduction at the end) into one `Kernel`. The back
end writes each kernel as a C function over blocks of 1024 items with unit stride; the runtime's driver
walks the shapes, packs operands that are strided or broadcast into blocks, and runs blocks on the
`par for` pool.

## Gradients

Vizier writes two functions for every function `f` that needs a derivative, from its SIR:

- `f.fwd`: `f` itself, which also saves what the way back needs (operands of non-linear operations, the
  blocks it ran) on a stack of values;
- `f.bwd`: the blocks in reverse, each instruction replaced by its derivative rule.

There is no tape of operations: the way back is compiled code, and Vizier fuses its kernels like any
others. Structs and lists get a shadow object of the same type that collects gradients.

## GPU

A tensor's storage says where it lives. For a GPU tensor the runtime runs the SPIR-V version of a kernel,
which Vizier writes from the same expression as the C version. On a GPU that shares memory with the CPU a
storage is one buffer both can use.
