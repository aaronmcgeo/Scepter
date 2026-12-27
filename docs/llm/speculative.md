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

- what a guess costs is the size of the small model compared with the large one, and the time for checking it;
- what it brings depends on how sure the small model was of all guesses so far, and on how often it was right lately.

When the small model is wrong most of the time, nothing is guessed any more, and it is tried again now and then.

**What checking costs depends on the processor.** A step for one token takes as long as the memory needs to deliver the weights. A second token
only needs what the processor takes to compute it. So the cost comes from the two limits that were measured once for this computer
([tuning.md](../tuning.md)): 0.12 to 0.13 of a step on the i3-1215U, whose VNNI instructions multiply 8-bit numbers fast, and 0.6 on a 2.2 GHz Xeon
without them. With experts it is more, because every token chooses its own. Until 2026-12-26 it was 0.2 everywhere, and on that Xeon guesses from the text
made a chat 4% slower.

No clock is involved while a text is written, so on the same computer the same seed gives the same text. On another computer, or after `scepter tune`, a text at
temperature 0 is still the same; one with chance in it can be another one, because more or fewer guesses use up more or fewer random numbers.

## Which models fit together

Both need the same vocabulary (E0609 if they do not have it), which models of one family usually have. Tested: SmolLM2 135M with 360M and 1.7B,
Qwen2.5 0.5B with 1.5B.

## Without a second model: the text itself

Summaries, code and answers about a text repeat what is there already. So what followed the last words the last time is a good guess for what follows now:

```sh
scepter run --release examples/llm/chat.scep -- --model Llama-3.2-1B-Instruct-Q4_K_M.gguf
```

The chat does this by itself (`--no-lookup` turns it off). In a program of your own:

```python
problem = session.guess_from_text()
```

It works with every model, needs a few megabytes at most, and guessing costs next to nothing; only checking does. The text stays the same, as above. With `--draft` as
well, the small model guesses where the text has nothing to say.

i3-1215U, 160 tokens after each of 12 questions of each kind (`tests/llm/reference/tasks.json`: a chat, questions about code that want the changed code back, and
summaries of pages of this documentation), with and without guesses taking turns (`python tools/llm_guess.py text --count 160`, 2026-12-27). Tokens per second:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Llama 3.2 1B, Q4_K_M | chat | 25.0 | 29.7 | **1.19x** | 1.01 to 1.90, median 1.11 | 72% | 1.23 |
| Llama 3.2 1B, Q4_K_M | code | 24.3 | 30.9 | **1.27x** | 1.08 to 1.66, median 1.22 | 72% | 1.38 |
| Llama 3.2 1B, Q4_K_M | summary | 24.0 | 35.3 | **1.47x** | 1.11 to 1.93, median 1.55 | 75% | 1.61 |
| SmolLM2 1.7B, Q4_K_M | chat | 17.7 | 19.1 | **1.08x** | 0.96 to 1.38, median 1.06 | 48% | 1.09 |
| SmolLM2 1.7B, Q4_K_M | code | 16.3 | 34.2 | **2.09x** | 1.33 to 3.53, median 2.07 | 93% | 2.88 |
| SmolLM2 1.7B, Q4_K_M | summary | 16.0 | 27.6 | **1.72x** | 1.26 to 3.27, median 1.67 | 81% | 2.12 |
| Qwen2.5 1.5B, Q4_K_M | chat | 20.4 | 23.7 | **1.16x** | 1.00 to 1.91, median 1.11 | 69% | 1.23 |
| Qwen2.5 1.5B, Q4_K_M | code | 19.8 | 42.4 | **2.14x** | 1.30 to 3.66, median 2.44 | 93% | 2.76 |
| Qwen2.5 1.5B, Q4_K_M | summary | 19.7 | 28.9 | **1.47x** | 1.10 to 2.91, median 1.40 | 77% | 1.68 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | chat | 67.1 | 77.4 | **1.15x** | 0.96 to 2.63, median 1.00 | 78% | 1.26 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | code | 60.0 | 67.3 | **1.12x** | 0.96 to 1.40, median 1.09 | 77% | 1.42 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | summary | 58.5 | 67.1 | **1.15x** | 0.95 to 1.50, median 1.13 | 72% | 1.47 |

With a temperature of 0.7, 64 tokens after each question:

| Model | | without | with | faster | for one question | right | tokens in a step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Llama 3.2 1B, Q4_K_M | chat | 25.5 | 27.3 | **1.07x** | 0.98 to 1.36, median 1.05 | 65% | 1.10 |
| Llama 3.2 1B, Q4_K_M | code | 24.5 | 31.7 | **1.29x** | 1.05 to 1.78, median 1.30 | 78% | 1.39 |
| Llama 3.2 1B, Q4_K_M | summary | 24.5 | 32.7 | **1.34x** | 1.06 to 2.23, median 1.22 | 72% | 1.45 |
| SmolLM2 1.7B, Q4_K_M | chat | 18.2 | 19.6 | **1.08x** | 1.00 to 1.16, median 1.06 | 45% | 1.08 |
| SmolLM2 1.7B, Q4_K_M | code | 16.9 | 25.5 | **1.51x** | 1.07 to 3.36, median 1.41 | 82% | 1.75 |
| SmolLM2 1.7B, Q4_K_M | summary | 16.6 | 25.7 | **1.55x** | 0.98 to 2.95, median 1.57 | 76% | 1.86 |
| Qwen2.5 1.5B, Q4_K_M | chat | 20.1 | 22.2 | **1.11x** | 1.00 to 1.40, median 1.08 | 57% | 1.15 |
| Qwen2.5 1.5B, Q4_K_M | code | 20.0 | 44.8 | **2.24x** | 1.42 to 3.87, median 3.31 | 95% | 2.78 |
| Qwen2.5 1.5B, Q4_K_M | summary | 20.0 | 28.4 | **1.42x** | 1.09 to 2.61, median 1.35 | 76% | 1.54 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | chat | 70.4 | 78.2 | **1.11x** | 0.95 to 2.00, median 1.00 | 79% | 1.19 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | code | 63.0 | 78.8 | **1.25x** | 0.97 to 1.62, median 1.26 | 84% | 1.52 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | summary | 58.1 | 61.1 | **1.05x** | 0.77 to 1.32, median 1.10 | 61% | 1.24 |

- **Where a text repeats what is there, it pays off**: code that comes back with small changes, and summaries.
- In a chat it brings 7 to 19%, because little is repeated.
- After all 36 questions, each model wrote the same 64 tokens as without guesses.
- For single questions it was between 0.77 and 3.87 times as fast.

How it works (`Lookup` in `stdlib/orb/llm.scep`): the places of all two, three and four tokens in a row are kept in a dictionary. The longest pattern that was there
before wins, the last time counts, and up to 7 tokens are copied from there. How many depends on how often guesses after such a pattern were right lately. The
usual name for this is *prompt lookup* or *n-gram drafting*.

## Without a second model: some of its layers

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

`python tools/llm_guess.py test`: very small models with random weights, where the guesses come from the model itself (all right), from half of it,
from a stranger (nearly all wrong), from the text, and from both; a million draws with the rule for sampled text; and 50 prompts for each pair of real models.
