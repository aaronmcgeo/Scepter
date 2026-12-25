# Ideas

Things that could be good and are not planned yet. Whoever builds one of them measures first.

- **Keys and values in 16 bits.** They are f32 now. At the start of a conversation they are 6% of the work of a token (SmolLM2-135M), after
  1,800 tokens much more: writing falls from 112 to 68 tokens per second with SmolLM2 and from 32 to 29 with Qwen2.5-0.5B. f16 would
  halve what is read, and the memory of the cache (94 MB for 2,048 tokens of SmolLM2), and make the logits less exact.
- **`vec` with sums of 8-bit products**, so that kernels like those in `sct_quant.c` could be written in Scepter.
- **Levels for your own loops.** A portable program chooses kernels for tensors only; functions with `vec` could be compiled for
  several levels too.
