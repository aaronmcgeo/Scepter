# Texts without an end

A model keeps something for every token that it has read: its keys and values. For 2,048 tokens that is 94 MB with SmolLM2-135M, and it grows with the text. When the room for it is full, there are two simple ways out, and both are bad: stop, or forget the oldest part and read all the rest
again.

Scepter does neither. When the memory is full,

1. **the first tokens stay**: the system prompt, and at least four tokens. A model leans on the first tokens of a text whatever they are; without them its answers fall apart ([Xiao et al., 2023](https://arxiv.org/abs/2309.17453), who call them *attention sinks*);
2. **the oldest quarter of the others goes**;
3. **what is left moves up.** Queries and keys are turned by an angle for their position, and what counts is the difference between two of them. So the keys that move are turned back by the same angle, all at once. Nothing is read again.

The chat does this by itself: a conversation can go on for ever, with the same memory. The rest is read again in three cases: when the system prompt fills more than half of the memory (the chat says so, and then forgets whole questions), when a new
text is longer than the room for it, and by a model that guesses (`--draft`) and has not kept up. `--ctx N`, or `--sink-window N`, says how many tokens that is.

In a program:

```text
s = m.session(2048)
s.go_on(4)        # the first 4 tokens stay
```

## What it costs

The model does not know any more what stood in the part that went. How much worse does that make it? SmolLM2-135M-Instruct, Q8_0, reads the test part of WikiText-2. The perplexity says between how many tokens it hesitates, on average: lower is better. i3-1215U, 2026-12-28:

| Memory | Perplexity of the same 7,168 tokens | Memory of the program |
| --- | --- | --- |
| all of it (8,192 tokens) | 17.92 | 679 MB |
| 4,096 | 17.99 | 460 MB |
| 2,048 | 18.28 | 320 MB |
| 1,024 | 19.43 | 252 MB |
| 512 | 23.32 | 218 MB |

**50,176 tokens in a row**, with room for 2,048: the program used 322 MB when the first tokens went and 323 MB at the end, and the last 1,024 tokens had a perplexity of 15.8, so nothing had fallen apart. (15.2 over the whole text; it differs from page to page, between 6 and 29.)

With one first token instead of four (19.44) or with 64 (19.65), the result with room for 1,024 is nearly the same.

## Together with guesses

Guessing ahead ([speculative.md](speculative.md)) still changes nothing in the text at temperature 0: the oldest part goes at exactly the same token, with and without guesses. The text itself can only guess from what is still there.

## How it is tested

- A second implementation of the network in NumPy (`tools/llm_tiny.py`) forgets in the same way, for five kinds of networks with random weights: the same tokens.
- A conversation of 30 turns with room for 120 tokens, with and without four kinds of guesses, and with texts that change in a part that has gone: the same tokens, and nothing is lost from the account of what was read.
- The same with early exit: one that is never sure writes the same tokens, and one that always leaves early still knows its whole text.
- `tests/llm/endless.scep` makes the table above. The part of `tasks.py llm-test` that checks it needs WikiText-2 (`tools/llm_perplexity.py` fetches it) and is skipped without it, as in the CI.
