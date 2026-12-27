---
title: "A 1B model chats on my i3, in my own language"
date: 2026-12-27
phase: 5
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below comes from bench/RESULTS-phase5.md, measured on my laptop. Edit it in your own voice before
publishing; nothing here is published. -->

## What I did

```text
> What is the capital of France?
The capital of France is Paris.
```

That is Llama 3.2 with 1.2 billion weights, on my i3 laptop with 8 GB of RAM. The network, the tokenizer and the sampling are written in Scepter. Only the inner loops are C.

It writes 25 tokens per second, which is faster than most people read. It needs 864 MB of memory. A 3B model works too, with 10 tokens per second.

As before, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote the code and logged every decision in `docs/decisions.md`.

## Is it fast?

llama.cpp is what people use for this, so that is the opponent. The same file, 4 threads, tokens per second:

| | Writing: Scepter | llama.cpp | Reading: Scepter | llama.cpp |
| --- | ---: | ---: | ---: | ---: |
| Qwen2.5 0.5B, 4 bits | 48.3 | 46.4 | 465 | 149 |
| Llama 3.2 1B, 4 bits | 25.2 | 24.3 | 208 | 198 |
| Granite 1B with experts, 4 bits | 70.6 | 64.2 | 386 | 189 |
| Llama 3.2 3B, 4 bits | 10.0 | 9.5 | 74.5 | 54.3 |

Writing is close to a tie, and it will stay one. For every token all weights have to come out of the memory, and my laptop delivers about 21 GB per second. Both programs use nearly all of that.

Reading a prompt is different. There the processor does the work, and there was room.

## The trick I like most

Ask a model to change your code, and most of the answer is a copy of the question. So Scepter looks up what followed the last words the last time, proposes it, and lets the model check
several words at once. If the guess is wrong, nothing is lost but a little time. The text is exactly the same.

Code comes back twice as fast with two of four models. In a normal chat it is only 7 to 19%.

## What surprised me

- We raced llama.cpp and lost in eight rows. Then it turned out that the charger had been unplugged in the middle of the race. Six of the eight gaps were never there. The other two were real, and
  they are closed.
- A test was green although the numbers were garbage. They were so wrong that they were not numbers any more, and a computer says that "not a number is larger than the limit" is false.
- `fib` got 15% slower without a single changed instruction. It had only moved to another address.
- Early exit, where the model stops thinking when it is sure, sounded great. With the models I tried, it is not worth it. It is in, and it is off.

## Where it loses

Language models do not run on my graphics chip yet. And one matrix product is 2 to 3% slower than before, because sharing the work
differently makes training faster. I took that trade.

## Next

Phase 6: Python. I want to import the packages that everybody uses, from Scepter.
