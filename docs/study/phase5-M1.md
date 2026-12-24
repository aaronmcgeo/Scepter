# Phase 5, M1: how a model file is opened in about 50 milliseconds

**The idea.** `fread` copies a file into memory. `mmap` (on Windows `MapViewOfFile`) only tells the system "these addresses
are that file". The first time you touch an address, the CPU raises a page fault and the system loads those 4 KB. So
opening 808 MB costs nothing until you use it. In C terms: you get a `const unsigned char *` to the whole file.

**Who calls `munmap`?** Nobody writes it down. The mapped file is a tensor of bytes, each weight is a view that shares its
buffer, and the buffer has a reference count like every other one (`runtime/tensor/sct_map.c`, `drop_storage` in
`sct_tensor.c`). The last view that dies unmaps the file.

**Two things that can go wrong, and what stops them.**

- *Writing.* Scepter reuses a buffer in place when nobody else holds it. For a read-only file that would crash, so
  `sct_t_unique` says "no" for mapped buffers, and a write makes a copy first.
- *Trusting the file.* A damaged file can say "4 billion tensors" or "this string has 2^63 bytes". The reader
  (`stdlib/orb/io/gguf.scep`) compares every count with the bytes that are left before it uses it. After the first error,
  `need` always says no, so every loop ends at once.

**A mistake worth remembering.** The first memory measurement said "0.1 MB". Scepter frees a value after its last use, so the
file was already closed when the test looked. The honest number is 7.4 MB.

## Three things to try

1. Run `scepter model-info` on a model, then change `min(c.context, 2048)` in `examples/llm/model_info.scep` to the full
   context. How much memory would a 131,072-token chat need?
2. In `need` in `gguf.scep`, take out the check `n < 0` and run `python tasks.py llm-test --only fuzz`. What finds the
   problem?
3. Print the first 20 words of a vocabulary: `g.texts("tokenizer.ggml.tokens")`. What is `Ġ`? (M2 has the answer.)
