# Guessing ahead

A large model writes slowly because it reads all its weights from memory for every token. Checking five tokens at once reads them only
once. So a small model guesses the next tokens, and the large one checks all of them in one step. As long as the guesses are right,
every step gives several tokens. The usual name for this is *speculative decoding*.

```sh
scepter run --release examples/llm/chat.scep -- --model SmolLM2-1.7B-Instruct-Q4_K_M.gguf --draft SmolLM2-135M-Instruct-Q4_K_M.gguf
```

```python
problem = session.guess_with(small)  # "" or why it cannot be
```

Everything else stays as it is: `read`, `writer`, all options of [sampling](sampling.md).

## What it brings

i3-1215U, 50 prompts, 64 tokens after each, with and without guesses taking turns (`python tools/llm_guess.py speed`, 2026-12-25). Tokens per
second:

| Model | guesses by | temperature | without | with | faster | for one prompt | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| SmolLM2 360M, Q8_0 | SmolLM2 135M | 0.0 | 45.4 | 67.8 | **1.50x** | 0.93 to 3.06, median 1.45 | 82% | 2.57 |
| SmolLM2 360M, Q8_0 | SmolLM2 135M | 0.7 | 47.7 | 66.5 | **1.39x** | 1.07 to 1.92, median 1.39 | 82% | 2.58 |
| SmolLM2 1.7B, Q4_K_M | SmolLM2 135M | 0.0 | 18.2 | 29.4 | **1.61x** | 1.04 to 2.42, median 1.62 | 79% | 2.83 |
| SmolLM2 1.7B, Q4_K_M | SmolLM2 135M | 0.7 | 18.4 | 28.9 | **1.56x** | 1.11 to 2.86, median 1.59 | 78% | 2.81 |
| Qwen2.5 1.5B, Q4_K_M | Qwen2.5 0.5B | 0.0 | 19.4 | 22.4 | **1.16x** | 0.80 to 1.64, median 1.13 | 82% | 2.26 |
| Qwen2.5 1.5B, Q4_K_M | Qwen2.5 0.5B | 0.7 | 19.7 | 22.0 | **1.12x** | 0.82 to 1.57, median 1.12 | 82% | 2.27 |

- **The larger the difference between the two models, the better.** SmolLM2 1.7B has 10 times the weights of its helper, Qwen2.5 1.5B only a
  little more than twice.
- It depends on the text. For single prompts it was between 0.8 and 3 times as fast: common phrases are easy to guess, and where
  the small model is often wrong, its guesses cost more than they bring.
- With a temperature of 0.7 the gain is a little smaller.
- The small model needs memory too, and reads the prompt as well, before the first token of the answer. The table is about writing only.

## The text does not change

**At temperature 0 the answer is the same, to the last token.** That is not only tested, there is a reason: up to 8 tokens at once are computed
with the same arithmetic, in the same order, as one token alone, so every number is the same bit for bit
(`SCT_EXACT` in `runtime/tensor/sct_kernels.c`). Then nothing else can be the likeliest token.

**With any other temperature the answer is another one, but not a different kind of one.** Each token comes with exactly the probability that the large
model gives it. If the small model drew token `x` with probability `q(x)` and the large one gives it `p(x)`, it is kept with probability
`p(x) / q(x)` (always, if `p` is larger). If it is refused, another token is drawn from what `p` has more than `q`. This is the rule of
[Leviathan et al.](https://arxiv.org/abs/2211.17192) and [Chen et al.](https://arxiv.org/abs/2302.01318). The same seed gives the same answer, but
not the same as without guesses, because more random numbers are drawn.

## How many tokens are guessed

At most 7. The next guess is made if it is expected to bring more than it costs:

- what a guess costs is the size of the small model compared with the large one, and 0.15 steps for checking it;
- what it brings depends on how sure the small model was of all guesses so far, and on how often it was right lately.

When the small model is wrong most of the time, nothing is guessed any more, and it is tried again now and then. No clock is involved, so the
same seed always gives the same text.

## Which models fit together

Both need the same vocabulary (E0609 if they do not have it), which models of one family usually have. Tested: SmolLM2 135M with 360M and 1.7B,
Qwen2.5 0.5B with 1.5B.

## Without a second model

`model.thinner(step, ends)` is the same model with only every `step`-th layer, and the first and last `ends` ones. It shares the weights, so
it needs no memory for them, and can guess for the whole model:

```python
problem = session.guess_with(model.thinner(4, 10))
```

**With the models here this does not help.** SmolLM2-360M, 32 layers, 20 prompts:

| Layers left | right | tokens in a step | speed |
| --- | --- | --- | --- |
| 20 (`thinner(2, 4)`) | 17% | 1.04 | 0.88 times |
| 24 (`thinner(2, 8)`) | 45% | 1.10 | 0.93 times |
| 23 (`thinner(4, 10)`) | 48% | 1.11 | 0.92 times |
| 25 (`thinner(8, 12)`) | 63% | 1.16 | 0.94 times |

A small model that was trained as one is right 80% of the time and costs a third as much. Papers report gains with much larger models, which have
more layers to spare.

## Tests

`python tools/llm_guess.py test`: very small models with random weights, where the guesses come from the model itself (all right), from half of it, and
from a stranger (nearly all wrong); a million draws with the rule for sampled text; and 50 prompts for each pair of real models.
