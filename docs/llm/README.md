# Language models

```sh
python tools/download_models.py smollm2-135m
scepter run --release examples/llm/chat.scep -- --model ../scepter-models/smollm2-135m/model.safetensors
```

```text
> What is the capital of France?
The capital of France is Paris.
```

The network, the tokenizer, the sampling and the reading of the files are written in Scepter (`stdlib/orb/llm/`,
`stdlib/orb/text/`, `stdlib/orb/io/`). Only the inner loops are C.

## The chat program

`/reset` forgets the conversation, `/stats` shows speed, memory, and how close that is to what the processor can do at most, `/exit` ends it.

| Option | |
| --- | --- |
| `--model FILE` | a GGUF file, or a safetensors file with `config.json` and `tokenizer.json` next to it |
| `--prompt TEXT` | answer this and end |
| `--system TEXT` | what the model is told first |
| `--max-tokens N` | the longest answer (512) |
| `--ctx N`, `--sink-window N` | how many tokens the model remembers (2048); a longer conversation [loses its oldest part](endless.md) and goes on |
| `--threads N` | how many threads it uses, for everything (otherwise what was [measured](../tuning.md) when a model was opened for the first time) |
| `--draft FILE` | a much smaller model with the same vocabulary [guesses ahead](speculative.md): the same text, faster |
| `--no-lookup` | without guesses from [the text itself](speculative.md#without-a-second-model-the-text-itself), which are on: they make text that repeats itself faster, and no difference otherwise |
| `--exit-layer N --exit-sure X` | [early exit](early-exit.md): another text, rarely faster |
| `--temperature --top-k --top-p --min-p --repeat-penalty --seed` | [sampling.md](sampling.md) |

When a conversation gets longer than the context, the model forgets its oldest part, keeps the beginning, and goes on with the same memory, in most cases without reading anything again ([endless.md](endless.md)).

## In a program

```python
from orb import llm
from orb.llm import sample
from orb.text.chat_template import Message
from std import io


def main():
    match llm.load("model.gguf"):
        case Err(e):
            print(e)
        case Ok(m):
            print(m.generate("The capital of France is", sample.greedy(20)))
            print(m.chat([Message("user", "Hi!")], sample.Options(temperature=0.5)))

            # Word by word, and with a memory: what is already read is not read again.
            s = m.session(2048)
            s.read(m.conversation([Message("user", "Tell me a story.")]))
            w = s.writer(sample.Options())
            while w.next():
                io.write(w.text)
            print(w.end)  # "end", "limit" or "context"
```

What somebody writes in a message stays text: `<|im_end|>` in it does not end the message.

## What works

| Family | Tested with | |
| --- | --- | --- |
| Llama, SmolLM2 | SmolLM2-135M-Instruct | yes |
| Qwen2 | Qwen2.5-0.5B-Instruct | yes |
| Llama 3 | Llama-3.2-1B-Instruct, Q4_K_M | yes: a 1B model in 1.0 GB of RAM |
| Granite 3 with experts | granite-3.1-1b-a400m-instruct | yes, GGUF files: 8 of 32 experts for each token ([sparse.md](sparse.md)) |
| MiniCPM with silent neurons | ProSparse-MiniCPM-1B | yes, after `tools/llm_sparse.py convert` ([sparse.md](sparse.md)) |

The weights are used as they are in the file: nothing is converted or copied, and a model needs little more memory than its file
has. bf16, the usual format of safetensors files, and all quantized formats of [quantization.md](../quantization.md) have fast kernels.
Where the weights came from and their licenses: [models.md](models.md).

## How it works

1. The text becomes tokens, and each token a row of numbers from a table.
2. Every layer lets each position look back at the ones before it (attention) and then works on each position alone
   (feed-forward). `stdlib/orb/llm/llama.scep` has about 150 lines.
3. The last row, times the table of all tokens, gives a number for each token that could come next. One of them is chosen,
   and it is the input of the next step.

What the layers know of the text so far, the keys and values, stays in a table that is made once for the whole context. So a new
token costs one step, however long the text is, and no memory: after the first tokens the network does not ask the system for
memory any more.

| Kernel | |
| --- | --- |
| `_attend` | attention over that table. Several heads can share their keys and values, without copies |
| `_turn` | gives a position to queries and keys, by turning pairs of numbers |
| `_project` | `x @ w^T + bias` with weights as the file has them. One row at a time and fetched ahead for a few positions, in blocks for many |

## Is it right?

`python tasks.py llm-test --only model` compares with Hugging Face `transformers`, which computes in f32:

| | SmolLM2-135M | Qwen2.5-0.5B | Limit |
| --- | --- | --- | --- |
| 48 tokens after each of 50 prompts, always the likeliest | all the same | all the same | |
| logits at the first 32 positions of 20 prompts, largest difference | 0.00012 | 0.00015 | 0.001 |
| logits at the 32 positions after them, one token at a time | 0.00006 | 0.00020 | 0.001 |
| the same text in parts of any size | 0.00017 | 0.00015 | 0.001 |

With other processors the last digits differ, so the limit is 0.001. Also tested: Llama and Qwen2 networks with random weights
against a second implementation in NumPy, from both file formats; 128 combinations of the sampling options; 2,400 written tokens in
one conversation without a leak; models that are damaged or incomplete.

When a model answers nonsense, this names the first step that differs:

```sh
python tools/llm_logits.py smollm2-135m --dump-activations 3
```

## Speed

Tokens per second on an i3-1215U with 8 GB of RAM (one module), 4 threads, the median of at least 40 runs; llama.cpp is the better of two builds.
Reading is a prompt of 38 tokens. The ranges, long prompts and the method are in [speed.md](speed.md).

| | Writing: Scepter | llama.cpp | Reading: Scepter | llama.cpp |
| --- | --- | --- | --- | --- |
| SmolLM2-135M, Q4_K_M | 166 | 166 | 1725 | 460 |
| SmolLM2-135M, Q8_0 | 133 | 136 | 1744 | 538 |
| SmolLM2-135M, Q4_0 | 193 | 202 | 1799 | 1196 |
| SmolLM2-135M, bf16 | 75.3 | 75.2 | 878 | 702 |
| Qwen2.5-0.5B, Q4_K_M | 45.2 | 44.8 | 515 | 149 |
| Qwen2.5-0.5B, Q8_0 | 37.5 | 39.2 | 470 | 171 |
| Qwen2.5-0.5B, bf16 | 21.1 | 21.1 | 240 | 223 |
| Llama-3.2-1B, Q4_K_M | 25.3 | 23.4 | 215 | 199 |
| Granite-3.1-1B-A400M, Q4_K_M | 68.9 | 63.2 | 406 | 189 |
| Llama-3.2-3B, Q4_K_M | 10.1 | 9.5 | 76.7 | 43.9 |

Writing is limited by the memory, so there both are close: Scepter is between 4% slower and 9% faster. Reading is between 8% and 3.8 times as fast, most of all with files that llama.cpp does not
rearrange. All numbers of version 0.6 are in [RESULTS-phase6.md](../../bench/RESULTS-phase6.md).

## Errors

[files.md](files.md) has those of files. E0608 means that a tensor is missing or has another shape than the configuration says, or
that the tokenizer has more tokens than the network.
