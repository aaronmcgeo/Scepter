# Phase 5, M3: the first chat

**The idea.** A language model is one function: the text so far goes in, a number for every possible next token comes out. Take
one token, add it to the text, call the function again. Everything else is about not computing the same things twice.

**In C terms.** For each layer there are two arrays, `keys[context][...]` and `values[context][...]`, allocated once. Reading a token
writes one row into each and looks at all rows before it. That is the "KV cache". Without it, token 500 would mean reading 500
tokens again.

**Positions.** Attention compares a query with a key by a product, and a product does not know which one came first. So pairs of
numbers in both are turned like clock hands, by an angle that grows with the position. Two hands that are turned by 5 and 7
steps differ by 2 steps, so the product sees only the distance (`Rope` in `stdlib/orb/llm/llama.scep`).

**Where the time goes.** Writing one token with Qwen2.5-0.5B reads all of its weights once and does very little with each number. So the
memory is the limit, not the processor: 8 threads are slower than 4. The first version turned the 2 bytes of each number in the
file into 4 when it opened the model. Leaving them as they are, and widening them in the register just before the
multiplication, made writing more than twice as fast. M4 makes the numbers smaller still.

**Five surprises.**

- `self.keys[i] = row` copied the whole table every time: the field and a temporary both held it, so it was not allowed to
  change in place. A fifth of the time went there. The compiler now takes it out of the field first.
- Packing a matrix, the trick that makes large products fast, is a loss when only a few rows are multiplied with it.
- The order of reading matters. Four rows of weights at a time is good for the processor, but one row after the other, fetched a little
  ahead, is good for the memory: 22 GB/s instead of 17 (`dot` in `runtime/tensor/sct_kernels.c`).
- GGUF files of Llama have the rows of the query matrix in another order than the original. Without knowing that, a model writes
  a few good words and then nonsense.
- `transformers` 5 cuts digits for SmolLM2 differently from the model's own `tokenizer.json`. Our tests compare with the file.

## Three things to try

1. Ask the same question with `--temperature 0`, `0.7` and `1.8`. When does it get interesting, and when does it get broken?
2. In `Rope.turn`, use `0` instead of `at`. Which test fails, and what does the model write?
3. `/stats` after each question: how many tokens were read? Why so few for the second question?
