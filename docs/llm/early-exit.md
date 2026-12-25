# Early exit

Some tokens are clear long before the last layer. With early exit, the model looks at a layer in its middle whether it is already sure, and
if so, takes the token without the other layers.

**This changes the text, so it is off, and it is never part of the speeds that Scepter shows.** For more speed with the same text there is
[guessing ahead](speculative.md).

```sh
scepter run --release examples/llm/chat.scep -- --model model.gguf --exit-layer 24 --exit-sure 0.9
```

```python
problem = session.exit_early(24, 0.9)  # "" or why it cannot be
```

`sure` is the probability that the middle layer gives to its likeliest token, from 0 to 1.

## What it brings

i3-1215U, 20 prompts, 64 tokens after each, temperature 0 (`python tools/llm_guess.py exit --prompts 20`, 2026-12-25):

| Model | layer | sure | without | early exit | faster | left early | words as the whole model |
| --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 360M, Q8_0 | 16 of 32 | 0.5 | 45.9 | 48.4 | 1.05x | 30% | 77% |
| SmolLM2 360M, Q8_0 | 16 of 32 | 0.9 | 47.4 | 43.7 | 0.92x | 7% | 96% |
| SmolLM2 360M, Q8_0 | 24 of 32 | 0.5 | 47.8 | 46.9 | 0.98x | 34% | 80% |
| SmolLM2 360M, Q8_0 | 24 of 32 | 0.9 | 48.0 | 44.7 | 0.93x | 16% | 95% |
| SmolLM2 360M, Q8_0 | 28 of 32 | 0.5 | 48.7 | 48.6 | 1.00x | 66% | 76% |
| SmolLM2 360M, Q8_0 | 28 of 32 | 0.9 | 48.0 | 45.4 | 0.95x | 35% | 94% |
| SmolLM2 1.7B, Q4_K_M | 12 of 24 | 0.5 | 17.5 | 23.7 | 1.36x | 77% | 29% |
| SmolLM2 1.7B, Q4_K_M | 12 of 24 | 0.9 | 18.4 | 20.6 | 1.11x | 43% | 58% |
| SmolLM2 1.7B, Q4_K_M | 18 of 24 | 0.5 | 18.3 | 19.9 | 1.09x | 61% | 46% |
| SmolLM2 1.7B, Q4_K_M | 18 of 24 | 0.9 | 18.4 | 18.0 | 0.98x | 19% | 84% |
| SmolLM2 1.7B, Q4_K_M | 21 of 24 | 0.5 | 18.4 | 19.1 | 1.04x | 66% | 75% |
| SmolLM2 1.7B, Q4_K_M | 21 of 24 | 0.9 | 18.3 | 18.3 | 1.00x | 32% | 90% |

The last column says how many tokens are those that the whole model would have taken at that place.

**It is not worth it with these models.** Where nine of ten tokens stay the same, it is not faster. Where it is faster, the text is much worse: with
SmolLM2 1.7B, 1.36 times the speed means that only 29% of the tokens are the right ones. Two reasons:

- They were trained to answer after the last layer. What the middle says is a rough guess, and it is much too sure of it. Models trained for
  early exit do better.
- Looking costs time as well: the matrix that turns the state of a layer into a number for every token is 13% of the weights of SmolLM2-360M.

## How it works

A token that leaves early has no keys and values in the later layers, and the next tokens need them. So the state of such tokens waits. As soon as
a token goes all the way, those that wait go with it through the later layers, all in one step, which costs little more than one. After at most 7
exits in a row the model goes all the way in any case. When a session reads the next question, it first does the same, so nothing is missing.
