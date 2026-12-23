---
title: "Scepter beats PyTorch on my laptop, and now it has an editor"
date: 2026-12-23
phase: 4.5
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below comes from bench/history.md, docs/perf/ and
docs/demos.md, measured on my laptop. Edit it in your own voice before publishing; nothing here is published. -->

## What I did

Last time Scepter trained a small GPT, and PyTorch did it a little faster. That bothered me. Now it is the other way
round, on the same i3 laptop with 8 GB of RAM:

| | Scepter, ms | PyTorch, ms |
| --- | ---: | ---: |
| GPT, training step | 156.95 | 242.64 |
| GPT, inference | 48.28 | 76.51 |
| MLP, training step | 3.99 | 7.50 |
| matmul 1024 | 7.69 | 9.15 |

(6 threads each.)

PyTorch uses its own fast attention here (`scaled_dot_product_attention`), not a slow version written by hand. I could
not compare with `torch.compile`: on Windows it needs Microsoft's compiler, and my C: drive is full.

As before, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote the code and logged
every decision in `docs/decisions.md`.

## The part I like most

I thought the threads were the problem: my laptop has two fast cores and four slow ones, and the fast ones might be
waiting. We measured it. They were not. The program was simply walking through the same big tensors again and again.

Attention was eight steps, each over 6 MB. Now it takes 48 rows, does all eight steps with them while they are in the
cache, and moves on. The steps are the same. The walking is gone.

## It has an editor now

There is an extension for VS Code. It shows errors while you type, and when you point at a tensor it shows its shape. It
uses the compiler itself, so the editor and the compiler never disagree. `scepter fmt` formats the code, and Neovim works
too.

## The GPU works, and it is slower

Scepter can use GPUs through Vulkan now, without installing anything. A whole GPT training step runs on the graphics chip
in my laptop, and nothing is copied, because it shares its memory with the processor.

It is also slower than the processor. The fast attention is only for the CPU so far, and my graphics chip is small. I
would rather say that than leave it out.

## What surprised me

- One test said for a while that the GPT ran on the GPU and matched PyTorch. It ran on the CPU. A single line in the
  library had moved the model back. A green test only proves what it really runs.
- PyTorch has a bug that we found by accident: the third derivative of its `layer_norm` is wrong. Finite differences
  agree with Scepter.
- Benchmarking on a laptop is hard. On battery the same program takes up to three times as long. So the benchmark tool
  now races the old version of Scepter, the new one and the old one again. If the old one is not as fast as itself, the
  numbers are worth nothing.

## Next

Phase 5: smaller numbers. Weights with 8 and 4 bits, so that bigger models fit into 8 GB.
