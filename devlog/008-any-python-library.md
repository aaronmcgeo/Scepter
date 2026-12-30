---
title: "Any Python library, from my own compiled language"
date: 2026-12-30
phase: 6
draft: true
---

<!-- DRAFT written by Claude in autonomous mode. Every number below comes from bench/RESULTS-phase6.md, docs/perf/phase6.md and docs/phase6-report.md, measured on my laptop. Edit it in your own voice before
publishing; nothing here is published. -->

## What I did

```python
from python import numpy as np

a = np.arange(6).reshape(2, 3)
print(a.T @ a, a.mean())
```

That is a whole Scepter program. It is compiled, and it uses the NumPy that is already on my computer. pandas, matplotlib, requests and PyTorch work the same way.

It goes in the other direction too. I write one slow function in Scepter, put `@export` above it, and Python imports it. A Mandelbrot picture takes Python 165 milliseconds, NumPy 24.5, and Scepter 8, with the same simple loops.

And nobody needs Rust any more to try it. One line installs everything, for one user, without an administrator.

As before, I worked with Claude Code in autonomous mode: I set the goal and the rules, Claude wrote the code and logged every decision in `docs/decisions.md`.

## How it works, in short

Scepter does not translate Python. When the program starts, it looks for the Python on the computer, loads it into the same process, and asks it to do things. Everything that comes from there has the type `py`, and the compiler
knows nothing about it. To get a real number out, I write `int(x)`. From there on, everything is checked again.

Large arrays are not copied. NumPy and Scepter look at the same memory.

## The number I like most

A call from Python into Scepter cost 169 nanoseconds at first. We took every part out alone to see what it costs. The largest one was 73 ns: giving back Python's big lock and taking it again. A function that is over in no time does not need to do that.
Now it is 38 ns. An empty function of Python itself takes 20.

## What surprised me

- **The same bytes, 9% slower.** One small benchmark lost 9%, although its code had not changed. It stands at another address in memory. Move it by 16 bytes, and it is fast again. I still don't know why.
- **gcc made matrix products three times slower,** and we never saw it, because all of our tables were made with clang.
- **My proudest speed-up was mostly an illusion.** "Up to 22% faster" compared two threads with two threads. But nobody had used two before; it was four. The honest number is somewhere between 1% slower and 7% faster, with half of the threads.
- **A second agent that only looks for mistakes** found more than 200. Many were small, some were not: one could have deleted files of other programs.

## Where it loses

- llama.cpp writes 2 to 5% faster with small models in some formats (8 bits, and Q4_0).
- PyTorch is faster for some matrix products on a server at Kaggle: 128 x 128 with several threads, and large ones with two.
- A program without tensors takes about 10% longer than hand-written C.

## Try it

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.ps1 | iex
```

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.sh | sh
```

## Next

The things that Python has and Scepter does not: JSON, CSV, dates, regular expressions. Today I borrow them from Python. I want my own.
