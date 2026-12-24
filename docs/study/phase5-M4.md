# Phase 5, M4: small numbers

**The idea.** Writing a token reads all weights once, so the memory decides how fast a model writes. The only way out is to make the
weights smaller. A quantized weight has 4 to 8 bits instead of 16, and 32 of them share one scale: `x = d * q`, where `q` is a small
whole number.

**In C terms.** The simple way is to turn every `q` into a `float` and multiply. That works, and it is slow. The better way does the
sum in whole numbers first, `sum += q[i] * x[i]` with `int8_t`, and multiplies by the scale once for 32 numbers. For that, the
activations (the numbers that go through the network) are rounded to 8 bits as well.

**One instruction.** `vpdpbusd` multiplies 32 pairs of 8-bit numbers and adds them up in groups of four. An f32 instruction does 8 pairs. So
whole numbers are not only smaller, there are also four times as many in one step. It wants one side without a sign, so the sign
of the weight moves over to the other side (`signed_products` in `runtime/tensor/sct_quant.c`).

**Writing and reading are two problems.**

- *Writing:* one row of activations meets each weight once. The kernel only has to be faster than the memory. The trick was to scale 8
  blocks at once: one conversion for 256 weights instead of 8.
- *Reading:* many tokens meet the same weight. So 16 rows of weights are laid side by side in the cache and used for 6 tokens at a time
  (`tiles`). Nothing has to be added up at the end, and the processor is busy with multiplying only.

**Fewer steps.** The norm, the rounding, and all matrices that work on the same input are one loop now: queries, keys and values together,
gate and up together, and the last norm with the output. Threads are woken and waited for once instead of three times.

**Five surprises.**

- "Q4_K_M" is a name for a mixture. The files of the two small models are mostly 5 and 8 bits, and only 6 to 8% is `q4_k`.
- On battery, 4 threads were slower than 1. Windows parks most cores then, and our waiting threads kept the last ones busy, so the
  thread with the work could not run. Now a waiting thread offers its core to the others.
- My first test for "nothing was copied" counted requests for memory. It passed although something was copied. Measuring bytes found it.
- llama.cpp built with gcc wrote 34 tokens per second with OpenMP and 122 with its own threads. A comparison is only worth something if the
  other side runs as well as it can.
- The laptop itself changes: on battery it computes a tenth of what it can, and a browser takes two cores. The benchmark now says how
  busy other programs are.

## Three things to try

1. `SCEPTER_TENSOR=reference` uses the plain kernels. How much slower does a chat get? Does the text change?
2. Round the activations to 6 bits: 31 instead of 127 in `sct_row8_make`. What happens to the perplexity (`python tasks.py perplexity`)?
3. Set `SCT_OFFER` to 100000 and start the chat with twice as many threads as cores. Then set it back to 8.
