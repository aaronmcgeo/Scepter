# Study note P45-M4: a whole training step on the GPU

Code: [programs.rs](../../compiler/scepter-vizier/src/gpu/programs.rs) (the shaders),
[sct_gpu.c](../../runtime/gpu/sct_gpu.c) (the runtime). Reference: [docs/gpu.md](../gpu.md).

## The idea

After M3 the GPU could do everything that works number by number. A neural network needs two things more: **matrix
products**, and **looking things up** (word 17 -> row 17 of a table). Backwards, looking up becomes *adding*: every
use of row 17 adds something to its gradient.

## Step by step: `a @ b` on the GPU

1. The result is cut into tiles of 32 x 32. One **workgroup** (64 invocations that work together) computes one tile.
2. The workgroup copies 32 columns of its rows of `a` and 32 rows of its columns of `b` into its **shared memory**, a
   small and very fast memory on the chip. In C terms: a local array instead of a pointer into the heap.
3. A **barrier**: everybody waits until everything is copied.
4. Each invocation computes 4 x 4 numbers of the tile from that. Then the next 32 columns.

Without step 2 every number would be fetched from the slow memory 32 times.

## Key ideas

- **Do not let two workers write to the same place.** Adding by position is dangerous: if two invocations add to row 17
  at once, one addition can get lost. Usually that needs *atomic* additions. Here the work is divided differently: one
  invocation does a whole column, so nobody else touches its items.
- **One shader for all types.** A copy does not care what it copies. The shaders for copies and lookups move 32-bit
  words; an i64 is simply two of them.
- **Check first, then compute.** A shader cannot say "index out of range". So the CPU looks at the positions before it
  sends the work, and the error is the same on both devices.
- **A GPU is not faster by itself.** This one shares its memory with the CPU and is a small one. For large matrices it
  reaches about three quarters of the speed of the CPU.

## What the tests found, and what they did not

- **A model that never moved.** `orb.set_parameters` put every weight back on the CPU. The "GPT on the GPU" test of M3
  compared CPU results with PyTorch and was green. `--gpu-report` would have said it: *0 operations*. Now the tests read
  the report too. A green test only proves what it really runs.
- **A missing barrier between two batches.** No test failed, on either driver: both run batches one after the other
  anyway. The specification does not promise that. It was found by reading, not by testing.
- **A checker that says nothing.** Vulkan's validation layer finds missing barriers, in theory. Before believing its
  silence, it got a build with *no* barriers at all. It was silent there too, so its silence was worth nothing.

## Three things to try

1. In `programs.rs` set `TILE` to 64 and `SIDE` to 16 and run a product of 2048 x 2048. Then try 64 x 64. Why does one
   get faster and not the other?
2. Take the two `s.barrier()` out of `product` and run `python tasks.py gpu-test --quick`. Which sizes go wrong first?
3. Run `examples/ai/mlp_synthetic.scep` with `--gpu-report -- --device gpu`. How many batches does one step take, and what
   makes the CPU wait?
