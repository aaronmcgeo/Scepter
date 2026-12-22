---
title: "Scepter trains a tiny GPT on an i3 laptop"
date: 2026-12-22
phase: 4
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below comes from bench/RESULTS-phase4.md,
docs/demos.md and docs/phase4-report.md, measured on 2026-12-22 on my laptop. Edit it in your own voice
before publishing; nothing here is published. -->

## What I did

Scepter can train neural networks now. Phase 4 added tensors, gradients, and Orb, a small library written in
Scepter itself. To prove it, I trained a GPT with 1.8 million parameters on Shakespeare, one character at a
time, on an i3 laptop with 8 GB of RAM. The tensors took 206 MB.

After 1,000 steps it writes this:

```text
QUEEN, before Paring:
And for to the more have, when confur.
```

Not Shakespeare. But it learned names in capitals, line lengths and what a play looks like.

As before, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote the code
and logged every decision in `docs/decisions.md`.

## The part I like most

The compiler knows the shape of every tensor. This does not compile:

```text
error[E0417]: tensor shapes do not fit for `@`
  = help: matmul needs A[..., M, K] @ B[..., K, N]; got K=784 vs 128
```

And `grad` is part of the compiler. It reads your function and writes the code that computes the gradient, so
nothing has to be recorded while the program runs.

## Numbers

Milliseconds, 6 threads each, on the same laptop:

| | Scepter | PyTorch |
| --- | ---: | ---: |
| GPT, training step | 228 | 216 |
| GPT, inference | 66 | 58 |
| Small network, training step | 4.2 | 6.6 |
| Matrix product, 1024 x 1024 | 8.4 | 9.4 |

My goal was 200 ms for the GPT step. I missed it. With 8 threads it even gets slower and less steady, and I do
not know why yet.

## What surprised me

Two old bugs. The new tests found that version 0.2.0 could free a value too early in code as simple as
`[a, b, a]`. One of the project's own test files had even recorded the wrong code as correct.

## What is still missing

Everything runs on the CPU. The missing speed, too.

## Next

Phase 4.5: a Vulkan back end, so the laptop's own GPU can help.
