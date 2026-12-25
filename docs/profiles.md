# Profiles: a program that has seen itself run

A compiler has to guess: which way does this `if` usually go, how often does this loop turn, which function matters? With a profile it knows.

```sh
scepter build --release --profile program.scep -o counting   # 1. a program that counts
./counting                                                   # 2. let it do typical work; it writes program.profile
scepter build --release --use-profile program.scep           # 3. a program that uses the counts
```

`run` knows the same options. Several runs add up: each one adds its counts to the file.

| | |
| --- | --- |
| `--profile` | the program counts how often each part of it runs, and writes that when it ends |
| `--use-profile` | the counts go to the optimizer |
| `--profile-file <path>` | another file than `<program>.profile`; for the running program: `SCEPTER_PROFILE` |
| `--vizier-report` | with `--use-profile` it starts with the functions that did most of the work |

**The result of a program never changes**, only its speed. All programs of the test suite run with counters and then with their counts, and have to
print the same.

## What it brings

i3-1215U, `--release`, 25 runs of each, taking turns, all on one fast core (`python bench/profiles.py`, 2026-12-26):

| Program | without | with a profile | faster | best of each |
| --- | --- | --- | --- | --- |
| tokenizer (text to tokens; counted with another model's vocabulary) | 11.4 ms | 10.4 ms | **1.09x** | 1.08x |
| fannkuch | 240.6 ms | 222.0 ms | **1.08x** | 1.11x |
| spectral_norm | 53.4 ms | 52.6 ms | 1.02x | 1.00x |
| binary_trees | 242.5 ms | 242.4 ms | 1.00x | 1.03x |
| JSON reader, a file of 7 MB | 223.5 ms | 224.3 ms | 1.00x | 0.99x |
| nbody | 59.1 ms | 60.4 ms | 0.98x | 1.01x |
| fib | 32.0 ms | 32.9 ms | 0.97x | 1.00x |
| mandelbrot | 96.3 ms | 100.7 ms | 0.96x | 0.99x |

- **It pays off where a program has many branches and calls**, like the tokenizer.
- In a program that is one tight loop there is nothing to learn. A few percent up or down are then mostly luck: the same loop at another place in
  memory. Measure your own program before you decide.
- It does nothing for matrix products and language models. Their time is spent in kernels, which have [their own way](tuning.md) of getting faster.

## How it works

1. Every block of the program (a piece without jumps) gets a counter, after derivatives are made and before anything is inlined.
2. The program writes the counters, with the name of each function and a hash of what it looks like.
3. In the second build the same blocks get their counts back. A function that has changed since then is left out, and the compiler says so; a comment or
   a function that only moved changes nothing.
4. The counts become weights of branches, how often a function is called, and from which count on something is hot. LLVM uses that to decide what to inline,
   how to unroll loops, and to put the usual way in one line. Functions that never ran are kept out of the way.

`scepter_vizier::profile` reads the file and `scepter_ir::profile` turns counts into weights. The C back end only marks branches that nearly always go one way.

One thing is left out on purpose. LLVM is not told how often a function is called that calls itself: it then inlined less of `fib` into `main`, because that call
happens only once, and the program was 14% slower.

Counting costs time: the counting program is slower and should not be the one you give away. With `par for` a few counts can get lost, because
the threads do not wait for each other; for a profile that does not matter.
