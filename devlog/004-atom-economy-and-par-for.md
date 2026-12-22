---
title: "Atom Economy: memory with no garbage collector pauses"
date: 2026-12-22
phase: 3
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below comes from bench/RESULTS.md,
docs/atom-economy-report.md and docs/phase3-report.md, measured on 2026-12-22 on my laptop. Edit it
in your own voice before publishing; nothing here is published. -->

## What I did

Phase 3 gave Scepter real memory management. Until now a compiled program never freed anything: it
just kept allocating until it ended. Now every object is freed the moment its last reference goes
away, with no garbage-collector pauses. I call the design "Atom Economy": precise reference counting
as the base, then compiler passes that remove most of the counting.

Phase 3 also added modules (`import std.math`), a standard library written in Scepter itself
(strings, files, time, random numbers, dicts and sets), a second back end that writes LLVM IR, and
`par for`, a loop whose iterations run on every core.

As before, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote
the code and logged every decision in `docs/decisions.md`.

## The part I like most

`par for` refuses to compile a data race:

```python
par for i in range(n):
    total += i        # error[E0415]: possible data race
    out[i] = i * i    # fine: every iteration writes its own item
```

The checker follows values (if `row = grid[i]`, then `row.append(x)` is a race too) and looks inside
the functions you call (a function that changes its argument cannot be given shared data). Printing
is rejected as well, because the lines would come out in a different order every run. What passes the
checker gives exactly the same output as running the loop one iteration at a time, which is how the
Python prototype runs it, so the old "compiled output must equal the prototype" rule still holds.

On my laptop (4 cores, 8 threads) a Mandelbrot loop runs 4.9 times faster with `par for` than on one
thread.

## What surprised me

The counting itself is cheap to get right and expensive to leave in. A matrix multiply over a list of
lists did 672 million count changes; after the optimizations it does 771, and runs about twice as fast.

The biggest speed bug of the phase was not in my code at all. On Windows, the LLVM back end was quietly
building without link-time optimization, because Rust's `Command::new("ld.lld")` does not look for
`ld.lld.exe` (it only adds `.exe` to names without a dot). And even with it, LLVM refused to inline the
small C helpers, because they were compiled for my CPU and the IR functions were not. Fixing both made
one benchmark five times faster.

## Numbers

Time relative to hand-written C (1.00 = as fast as C; LLVM back end, release build):

| Benchmark | Scepter |
| --- | ---: |
| mandelbrot | 0.95 |
| spectral_norm | 1.25 |
| fib | 1.13 |
| binary_trees | 1.12 |
| fannkuch | 1.23 |
| matmul | 1.45 |
| matmul2d | 1.36 |
| nbody | 2.07 |
| word_freq | 2.90 |
| **geometric mean** | **1.41** |

The goal was "within 10% of C". I did not reach it. My laptop is noisy (it mixes fast and slow cores,
so single numbers move by 10 to 30% between runs), but the two outliers are real: nbody keeps its
bodies as separate heap objects where C uses a fixed array of structs, and word_freq does two hash
lookups per word where C does one. Both have clear next steps.

## What is still missing

SIMD vector types (`vec[f32, 8]`) moved to Phase 4. So did the bigger speed work: structs stored
inline in lists, bounds checks moved out of loops.

## Next

Phase 4: tensors, automatic gradients (`grad`) and the first GPU work (Vulkan).
