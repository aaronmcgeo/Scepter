# Speed in version 0.6

What was tried, what it brought, and what it did not. Laptop: i3-1215U (2 fast cores with two threads each, 4 slow ones), 8 GB, Windows 11, on
mains power, nobody working on it. A virus scanner and an editor were open. "Taking turns" means that both ways ran alternately, so that heat and other programs hit both.

## A call from Python

A function of a Python module (`scepter build --python-module`), called in a loop on one fast core, 40 rounds, taking turns (2026-12-28):

| | Before | Now |
| --- | --- | --- |
| a function that does nothing | 169 ns | **38 ns** |
| a function that adds two numbers | 213 ns | **69 ns** |

An empty function of Python itself takes 20 ns. [bench/phase6/python-modules.md](../../bench/phase6/python-modules.md) has 46 and 81 ns, because there the system chooses the core.

First every part was taken out alone, to see what it costs:

| Part | Its share of the 169 ns |
| --- | --- |
| giving Python's lock back and taking it again | 73 ns |
| the module's own lock, three times | 25 ns |
| clearing 1,200 bytes, of which most are only for errors | 6 ns |
| the two places to come back to after an error (`setjmp`) | 4 to 5 ns each |

What was done about it:

- A function that is over in no time keeps Python's lock. The compiler decides that: no loops, at most 300 instructions, and nothing that waits, prints or ends something large.
- A result that is a number is kept in the call itself. Before, it went through a list of one, which had to ask the system for memory.
- The arguments are taken from where Python puts them, without a tuple.
- Only what is read is cleared.

The two `setjmp` stayed: without them an error in a function could not come back to Python.

## Threads and cores

The i3-1215U has two fast cores and four slow ones. Two ideas, each measured alone: on products of matrices, a small network and a GPT with 6 and 8 threads, and on two language models, which read with 8 threads and write with 2.

1. **Give fast cores more work from the start.** Nothing: see below.
2. **Tie every thread to a core of its own.** With 8 threads: nothing for training, and reading 6 to 14% slower. With at most as many threads as cores, language models write much faster, and a GPT with 6 threads is
   6 to 10% faster. But for products of matrices with 6 threads there was no clear gain, and some runs took 10 times as long, when something else needed that core. So only language models do it. The numbers are in [tuning.md](../tuning.md).

Five ways to tie were compared (8 rounds of 12 runs for the GPT, 12 rounds of 3 for writing; against no tie):

| | GPT, 6 threads: training | using | writing, SmolLM2 | writing, Qwen2.5 |
| --- | --- | --- | --- | --- |
| one logical processor each | 0.93x of the time | 0.89x | 1.09x of the speed | 1.21x |
| **a whole core each (both of its threads)** | **0.94x** | **0.90x** | **1.10x** | **1.20x** |
| the same as a wish (CPU sets) | 0.96x | 0.93x | 1.08x | 1.19x |
| the "ideal processor" of Windows | 1.02x | 1.02x | 1.00x | 0.98x |
| only the workers, not the main thread | 1.00x | 0.99x | 1.04x | 1.11x |

A whole core won: as fast as one logical processor, and with two programs at once 15% faster (Qwen2.5-0.5B), where the wish brought nothing.

Two things only came out in a review. The main thread stayed on its core after a loop, and PyTorch, loaded then, counted two processors and stayed at half its speed; now the thread is free again
after every step of the model. And four programs at once were 35% slower on the same two fast cores; now only one at a time ties its threads, for one step of its model.

Then came the rows of the usual tables, with 4 threads for everything. Tied, reading was 30 and 41% faster, writing 3 and 2% slower: it waits for the memory, and a slow core is no help there. So writing is only tied when
there are enough fast cores.

**A trap at the end.** The first numbers compared 2 tied threads with 2 free ones, and said 8 to 22%. But nobody wrote with 2 free threads: `scepter tune` had found 4 for v0.5.0. Against 4 free threads, 2 tied ones are 2 to 5% faster
(12 rounds, three models). And with each version as its user has it, three races with three models found between 1% slower and 7% faster than v0.5.0 (40 rounds; v0.5.0 against itself: 0.99 to 1.01). That is the number that counts: as fast or a little faster, with half of the threads. The tuner had to learn it too:
left alone it took 3 or 4 threads, which are never tied. For reading it took now 6 and now 8 of 8 threads, because 6 tied ones look good in a short measurement; whole texts were read 7 to 14% slower with them. Now it begins with all, and what wins has to win twice.

## Products of matrices on a server

On Kaggle's Xeon (2 cores with 2 threads each, AVX2, **no AVX-512**) PyTorch was up to 20% faster in version 0.5. A notebook looked for the reason ([all numbers](../../bench/phase6/kaggle-matmul-cause.md)).

- **Not the reason:** the number of threads (4 are faster than 2 for Scepter too, although there are 2 cores), where they run, the depth of the blocks (512 instead of 384: 1 to 4% faster with 4 threads, nothing with 2), and AVX-512, which the
  machine does not have.
- **A part of it: tasks that are too small.** This processor has only 256 KB of second-level cache, and Scepter made the pieces of work as small as it allows, 12 rows x 32 columns. With 96 columns and 4 threads, products of 512 are 7% faster, of 256
  2%, and of 1,024 1% slower. That is the smallest number of columns now. With AVX2 it changes nothing on processors with 512 KB or more for each thread.
- **What helped then.** The place of the result is asked for a little early, up to four strips of the right matrix are copied at once (with 4 threads only from about 1,024 on: below that the pieces of work are single strips), blocks are equally deep, and large memory pages on Linux. And the left matrix is read where it is, without a copy, if the numbers of a
  row are next to each other. A transposed matrix is copied as before, and so is any matrix whose rows are more than 1,024 numbers apart on a processor with less than 512 KB of second-level cache for a core.
- **That rule rests on two processors, and its cause is not proven.** Kaggle's Xeon (256 KB) was 2% faster with the copy at 2,048; an i3-1215U (1.25 MB) is faster without it at 1,536 and 2,048. The size of the cache tells the two apart, but
  nobody has shown that it is the reason, and other processors may behave in another way.

**Now Scepter matches or slightly beats PyTorch from 256 up, at 4 threads, on Kaggle:** 4% faster to equal, with clang and with gcc (25 rounds). Two weaknesses are left there:

- **128 x 128:** 14 to 15% slower with 4 threads, 10 to 11% with 2. With one thread Scepter is 9% faster, so it is the work of several threads together that costs too much.
- **1,024 to 2,048 with 2 threads:** 2 to 12% slower. The innermost loop reaches 89 to 90% of what the processor can do, and 99% when its data is in the first-level cache.

**A flaw that only gcc showed.** Built with gcc 13.3 on Kaggle, a product took 3.3 to 3.5 times as long as PyTorch's and about three times as long as the same kernel built with clang; with gcc 15.2 on the laptop, twice as long as with clang. The 12 sums of the innermost loop were copied as one
block before and after it, and because of that gcc kept them in memory and wrote all 12 in every step. Now they are read and written one vector after the other, and gcc keeps them in registers: as fast as clang, with the same results to
the last bit. clang never had the problem, so the tables of this project, which were made with clang, did not show it. Whoever builds Scepter's programs with one of these versions of gcc, as on many Linux computers, had it in version 0.5.

Five rounds on Kaggle tried the changes one at a time: [all of them, also what did not help](../../bench/phase6/kaggle-matmul-rounds.md).

## What had become slower since version 0.5

`python tasks.py bench-compare` (2026-12-29, 2:51 AM) found four rows that were more than 5% slower than v0.5.0. Each was raced again (what the race of the final version found is in [RESULTS-phase6.md](../../bench/RESULTS-phase6.md)):

| | First | Again | Why |
| --- | --- | --- | --- |
| `binary_trees` | 1.06 | 1.07 to 1.09 (60 runs), **now 1.01** (40 runs) | Real. Since this version, freeing a chain of a million objects does not need a million calls inside of each other, which ended in a crash. Every freed object counted how deep it was; now it compares its place on the stack, which is cheaper. (In a `par for` a chain that long still ends with "recursion is too deep") |
| `fannkuch` | 1.08 | **1.09** (1.07 to 1.11, 80 runs, final version) | **Real, and not corrected.** The compiler gives LLVM the same code, apart from a note that the main function is not to be put into another one; the machine code of the function is the same, byte for byte. The runtime around it is longer, so its function stands at another address. The same bytes moved by 16 or 48 take as long as in v0.5.0, moved by 0 or 32 they take 5 to 11% longer (on a fast core alone 2 to 6%). Why the processor minds is not known |
| training a small network, 4 threads | 1.13 | 0.99 (40 rounds; v0.5.0 against itself: 1.00, half of the single rounds between 0.91 and 1.14) | noise |
| products of 1,024, 6 threads | 1.11 | 1.00 (24 rounds, paired) | noise |

## Tried, didn't help

- **Deal the loops by the speed of the cores.** Two ways: learned from how many pieces each thread did in the loops before, and by the kind of the core each thread was last on. Nearly always within 5% of equal parts, in both
  directions; training the small network with 6 threads was 13% slower with the second way. Taking work from others (since version 0.5) does the same already, and better. Taken out again.
- **Tie 8 threads to the 8 logical processors.** Products of 256 x 256 numbers 16% faster, everything else equal, reading 6 to 14% slower.
- **Leave the main thread free** while the workers are tied: it wanders onto their cores (see the table).
