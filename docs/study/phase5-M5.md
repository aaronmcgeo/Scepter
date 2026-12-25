# Phase 5, M5: one program, many processors

**The idea.** A C compiler turns `a[i] * b[i]` into the instructions of one processor. With `-march=native` that is yours, and the program is
fast. Copy it to an older computer and it dies with "illegal instruction". Compile it for old computers and it is slow on yours.
The way out: put several versions into the program and choose when it starts.

**In C terms.** `runtime/tensor/sct_kernels.c` is compiled five times, each time with other flags and with `-DSCT_LEVEL=avx2` or another name.
`sct_level.h` renames every function with `#define`, so `sct_t_matmul` becomes `sct_t_matmul_at_avx2`. Then `sct_dispatch.c` has a table of
function pointers, one row for each level, and one number that says which row counts. That is all "runtime dispatch" means.

**How a program knows its processor.** The instruction `cpuid` answers questions: "bit 5 of the seventh answer: AVX2?". A second
question goes to the operating system (`xgetbv`), because it has to save the wide registers when it switches threads. Only when both say
yes may the program use them.

**One product for all of them.** The product of 8-bit numbers was written for 32 bytes with one special instruction. Now the loop is written
once, with vectors of 16, 32 or 64 bytes, and only the step "multiply four pairs and add up" differs. AVX2 without that instruction, which is
what most computers have, needs three instructions for the step, and still reads 2 to 3 times as fast as before.

**Fast and slow cores.** With one shared counter every thread takes the next piece of work. Now each thread has a range of its own, and
the one that is ready first steals half of the longest rest. A range is one 64-bit number, "next" in the upper half and "end" in the lower
half, so one atomic instruction (compare and swap) can change both at once. No locks.

**Five surprises.**

- A loop inside a loop was not unrolled, so the sums went to memory and back in every step, and reading was 40% slower. The source looked
  fine. Only the machine code showed it. The same was true for the old kernels with 2 to 5 rows.
- The name `sct_dot8` with the ending `plain` is `sct_dot8_plain`, and that existed already. Hence the `_at_`.
- My formula for the block size looked more right than the old number, and was slower. The tuner had measured only one size of matrix.
- The checksum of Intel's emulator did not match. The page shows two checksums, and I had the one of the signature file. Checking both files
  proved it. Never run a download that does not match "because it is probably fine".
- The best measurement of the night was a quiet laptop. With a browser open the tuner wants more threads, because the browser takes some
  cores, and it is right: for that moment.

## Three things to try

1. `scepter build --release --portable examples/llm/chat.scep`, then start it with `SCEPTER_CPU=plain`, `sse4.2`, `avx2` and `avx2-vnni` and look
   at `/stats`. Which step brings the most for reading, which for writing, and why are they different?
2. Run `scepter tune`, look into `tune.json`, and set `depth` to 32. How much slower is `bench/phase4/matmul.scep`? Does the result change?
3. In `runtime/scepter_rt.c`, set `SCT_SPLIT` to 1: every thread gets one piece and nothing can be stolen. What happens to the time of
   training, and why is it worse on a processor with fast and slow cores?
