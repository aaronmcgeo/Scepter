# Draft: my own language runs Llama on an 8 GB laptop, and it holds its own against llama.cpp

*A draft. Not published. All numbers are from [bench/RESULTS-phase5.md](../../bench/RESULTS-phase5.md).*

Scepter is a compiled language with Python's syntax that I am building for one goal: train small, run big, on machines people already own. Version 0.5 runs real language models:
Llama, Qwen, SmolLM and a mixture of experts, straight from the GGUF files that everybody else uses.

The question I wanted to answer: is it fast, or does it only work? So I raced it against llama.cpp, which is what people use for this, and against PyTorch.

## The machine

An i3-1215U laptop with 8 GB of RAM in one module. Two fast cores, four slow ones, no graphics card worth mentioning. If it runs well here, it runs well in most places.

## Against llama.cpp

Same files, 4 threads, at least 40 timed runs for each number, engines taking turns in random order. Tokens per second, against the better one of two builds:

| Model | Writing: Scepter | llama.cpp | Reading: Scepter | llama.cpp |
| --- | --- | --- | --- | --- |
| SmolLM2 135M, Q8_0 | 134 | 131 | 1730 | 535 |
| Qwen2.5 0.5B, Q4_K_M | 48.3 | 46.4 | 465 | 149 |
| Llama 3.2 1B, Q4_K_M | 25.2 | 24.3 | 208 | 198 |
| Granite 3.1 1B, 8 of 32 experts, Q4_K_M | 70.6 | 64.2 | 386 | 189 |
| Llama 3.2 3B, Q4_K_M | 10.0 | 9.5 | 74.5 | 54.3 |

**Writing is nearly a tie, and that is physics.** To write one token, every weight has to come from memory once. My laptop reads about 21 GB per second, and both programs already use most
of it. Nobody can be twice as fast here without skipping work.

**Reading a prompt is where there was room.** There the processor is the limit. With 8-bit weights, and with the files of small models, Scepter reads about three times as fast. With real 4-bit
weights, for which llama.cpp has special kernels, the lead is 5 to 57%.

It also needs less memory: 864 MB for Llama 3.2 1B, where llama.cpp takes 1,359. That matters when there are only 8 GB.

## Against PyTorch

Not the same formats, so take it as an orientation. With Qwen2.5 0.5B, PyTorch in 8 bits writes 18.4 tokens per second and takes 4.4 GB. Scepter with 8 bits writes 38.4 and takes 0.6 GB.
Training a small GPT is 1.3 to 1.8 times as fast as in PyTorch on the same CPU.

## The trick that has its own table

When a model changes your code or sums up a text, much of its answer is already in the conversation. Scepter guesses the next words from there and checks several at once. The text stays exactly
the same, at temperature 0 token by token. Code comes back up to 2.1 times as fast, a chat only 7 to 19% faster. This is not in the table above, because it is not a fair race.

## Where it does not win

- On a Xeon at Kaggle, without the newest instructions, the lead in writing is only 2% with the smallest model, and one day earlier, with older code, llama.cpp was 6% ahead there.
- On that Xeon, PyTorch also multiplies single matrices 5 to 20% faster than Scepter. Training is still faster with Scepter.
- One product of matrices, 512 x 512 on all 8 threads, was 5% slower than in my last release on one night, and between 2% faster and 2% slower the next morning. 2 to 3% are real: the price of sharing work between threads in a way that makes training faster.
- Language models do not run on the graphics chip yet.
- I measured on one laptop and one cloud machine. Your numbers will be different.

## What went wrong

In the first big race Scepter was behind in eight rows. Part of the reason was silly: the charger was unplugged in the middle of it, and other programs were busy. Now the
tool waits when the laptop runs on battery and writes the clock next to every number. Two of the eight gaps were real, and those are closed.

## Try it

```sh
git clone https://github.com/aaronmcgeo/Scepter
python tools/download_models.py
python tools/llm_speed.py race smollm2-135m --threads 4,4
```

If you get numbers from another processor, good or bad, open an issue. I want both.
