# Study note: fusion and fast kernels (P4-M4)

**How it works.** `(a * b + c).exp()` would be three loops and three new tensors. Vizier joins them into one
loop (`fuse.rs`), and the back end writes it as a C function that works on 1,024 numbers at a time. The
runtime (`runtime/tensor/sct_kernels.c`) cuts the work into pieces and hands them to the threads.

**Key ideas**

- *Memory is slower than arithmetic*: a core adds numbers faster than it can fetch them. One loop instead
  of three means a third of the trips to memory.
- *Blocks*: 1,024 floats are 4 KB. They stay in the nearest cache while the loop works on them.
- *Matrix products* copy parts of both matrices first, so that the inner loop reads neighbours only. In C,
  compare looping over `a[i][j]` row by row and column by column.
- *Fixed pieces*: the size of a piece never depends on the number of threads, so results do not either.

**Three things to try**

1. `scepter check --vizier-report examples/ai/mlp_synthetic.scep`: which operations became one kernel?
2. Run a program with `--no-fuse` and compare the time.
3. `SCEPTER_CFLAGS=-DSCT_PROFILE scepter run --release bench/phase4/mlp.scep -- cpu xxxxx` prints where the
   time goes. What is first?
