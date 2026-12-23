# Study note P45-M3: the first numbers from the GPU

Code: [gpu.rs](../../compiler/scepter-vizier/src/gpu.rs) (kernels to shaders),
[sct_gpu.c](../../runtime/gpu/sct_gpu.c) (the runtime). Reference: [docs/gpu.md](../gpu.md).

## The idea

A GPU runs one small program (a **shader**) very many times at once, each time with another number. For
`y = tanh(a * b)` the shader is: *I am number i; read a[i] and b[i]; write y[i]*. That is the body of the C loop
without the loop. Vizier already has that body, the fused kernel, so it only has to be written down in
another language.

## Step by step: `(x * 2.0 + 1.0).mean()`

1. **Compile time.** Vizier fuses the three operations into one kernel and writes it as C and as **SPIR-V**, a
   kind of assembly for shaders. The words end up as an array in the program.
2. `orb.device("gpu")` loads the driver, picks a device, and finds memory that both sides see.
3. `x.to(gpu)` makes a second tensor object for the same buffer.
4. The kernel is **recorded**: which shader, which buffers, how many. Nothing runs yet.
5. The mean of a million items takes three passes: from 1,000,000 to 3,907, to 16, to 1.
6. `.item()` needs the number. Now the batch is **submitted**, and the CPU waits for its **fence**.

## Key ideas

- **The CPU and the GPU run at the same time.** That is where the speed comes from, and every hard bug. The
  rule here: a buffer knows the last batch that uses it, and whoever wants to touch it asks first.
- **A barrier is a promise about order.** Two operations in a batch may overlap unless a barrier stands between
  them. Too few give wrong numbers now and then, too many make the GPU wait for nothing. So one is recorded
  only where something really depends on something.
- **Shared memory is an advantage of small machines.** A big graphics card has to be sent everything. Your
  laptop's GPU reads the same memory chips as the CPU: moving a tensor is changing a label.
- **Falling back is a feature.** Whatever the GPU cannot do returns NULL, and the CPU does it in the same memory.
  That is why all of Orb worked on the first day, with matrix products still missing.

## What the tests found

- **A race.** `x[i] = v` wrote into a buffer that the GPU still had to read. A list of results held 126 where it
  should have held 6. The tests with 3 x 4 tensors never saw it.
- **"Worst error 0.00"** looked too good, so the test got more digits (0.0018 of what is allowed) and a second,
  harder one. A result that is too good deserves the same suspicion as one that is too bad.
- **Constants rounded by hand.** A script compared the polynomials with the CPU's header: 9 had lost their last
  digits. The error would have been too small for any test.
- Taking the barriers out makes `03_order.scep` fail, so that test really looks at them.

## Three things to try

1. Run `scepter run tests/gpu/03_order.scep --gpu-report -- gpu`. Then set `BATCH_OPS` in `sct_gpu.c` to 1 and
   run it again: what happens to the barriers and the batches, and why?
2. Add `KOp::Unary("tan", x)`... or first look how `cos` uses `sincos`, and write down which places a new
   function would need: the checker, the C loop, the shader, the gradient, the test.
3. In `sct_gpu.c`, set `CHUNK` to 16 (the shader gets it as a parameter). The results stay the same. How many
   passes does a million items take now?
