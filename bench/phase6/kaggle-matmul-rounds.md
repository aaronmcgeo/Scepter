# Products of matrices on Kaggle: one change at a time (2026-12-29)

The same machine as in [kaggle-matmul-cause.md](kaggle-matmul-cause.md): Xeon at 2.20 GHz (Broadwell), 2 cores with 2 threads each, 256 KB of second-level cache for a core, AVX2, no AVX-512. 4 threads, 12 rounds in random
order, all ways in every round. The numbers are medians of the ratios to PyTorch's time in the same round: **below 1 is faster than PyTorch** (2.11, with oneMKL). Every version computed the same number.

## Round 1: only gcc 13.3 could be used

| | 256 | 512 | 1024 | 2048 |
| --- | --- | --- | --- | --- |
| the kernel of version 0.5.0 | 3.28 | 3.41 | 3.36 | 3.52 |
| the same again | 3.34 | 3.43 | 3.43 | 3.47 |
| with 4 steps in a turn of the innermost loop | 1.81 | 1.86 | 1.90 | 1.90 |
| ten other changes, each alone | 3.25 to 3.59 | 3.33 to 3.74 | 3.38 to 3.71 | 3.48 to 3.79 |

gcc stored all 12 sums of the innermost loop in memory in every step. That hid everything else, so this round says nothing about the other changes. It was corrected before round 2.

## Round 2: the corrected kernel, with clang 22 and gcc 13.3

| | 256 | 512 | 1024 | 2048 |
| --- | --- | --- | --- | --- |
| clang, pieces of work as in version 0.5.0 (2 x 32) | 1.11 | 1.12 | 1.05 | 1.07 |
| the same again | 1.11 | 1.12 | 1.06 | 1.07 |
| 1. pieces of 96 columns | 1.09 | 1.08 | 1.07 | 1.07 |
| 1 + blocks of 512 rows | 1.09 | 1.04 | 1.05 | 1.04 |
| 1 + the next piece of the result is asked for early | 1.07 | 1.09 | 1.05 | 1.04 |
| 1 + the left matrix is packed with vectors | 1.02 | 1.06 | 1.05 | 1.06 |
| 1 + four strips of the right matrix are packed at once | 1.05 | 1.06 | 1.05 | 1.06 |
| 1 + blocks of equal depth | 1.05 | 1.03 | 1.04 | 1.05 |
| 1 + large memory pages | 1.04 | 1.07 | 1.04 | 1.04 |
| 1 + packed numbers are asked for early | 1.11 | 1.08 | 1.07 | 1.06 |
| 1 + a kernel of 4 x 24 and not 6 x 16 | 1.51 | 1.50 | 1.45 | 1.44 |
| **all but the last two** | **1.01** | **0.97** | **1.00** | **1.00** |
| all but the last two, gcc | 1.02 | 0.98 | 1.00 | 1.00 |

## Round 3: the left matrix is read where it is, without a packed copy

| | 256 | 512 | 1024 | 2048 |
| --- | --- | --- | --- | --- |
| clang, all changes of round 2 | 1.00 | 1.02 | 1.04 | 1.02 |
| the same again | 1.00 | 1.02 | 1.04 | 1.02 |
| clang, pieces of work as in version 0.5.0 | 1.06 | 1.09 | 1.04 | 1.06 |
| clang, without the copy | 1.12 | 1.15 | 1.17 | 1.16 |
| gcc, all changes of round 2 | 1.01 | 1.03 | 1.03 | 1.02 |
| gcc, without the copy | 0.99 | 1.01 | 1.02 | 1.02 |

Without the copy, clang computed the addresses of the rows with three more instructions in every step (27 and not 24), and this processor can take 4 in a cycle.

## Round 4: the addresses are computed once for three rows

25 rounds, 4 threads, against round 2 in the same round.

| | 128 | 256 | 512 | 1024 | 2048 |
| --- | --- | --- | --- | --- | --- |
| clang, without the copy | 1.000 | 0.987 | 0.991 | 1.003 | **1.021** |
| clang, round 2 against itself | 1.004 | 0.997 | 1.000 | 1.000 | 1.002 |
| gcc, without the copy | 0.989 | 0.973 | 0.982 | 0.992 | 1.008 |

As fast or faster up to 1,024, slower at 2,048.

## Round 5: what version 0.6 does on this processor

The left matrix is read where it is if its rows are at most 1,024 numbers apart, and copied as in round 2 otherwise. Version 0.6 does that only with less than 512 KB of second-level cache for a core, as here; with more it copies only transposed matrices.
The rule was measured on two processors only, this one and an i3-1215U, and why they differ is not proven. 25 rounds. Below 1 is faster.

| | 128 | 256 | 512 | 1024 | 1536 | 2048 |
| --- | --- | --- | --- | --- | --- | --- |
| 4 threads, against round 2, clang | 0.991 | 0.968 | 0.987 | 0.999 | 0.995 | 0.995 |
| 4 threads, against round 2, gcc | 0.951 | 0.958 | 0.975 | 0.977 | 1.009 | 0.998 |
| **4 threads, against PyTorch, clang** | **1.147** | **0.989** | **0.966** | **0.986** | **0.972** | **0.997** |
| **4 threads, against PyTorch, gcc** | **1.143** | **0.991** | **0.958** | **0.972** | **0.979** | **1.001** |
| 2 threads, against round 2, clang | 0.947 | 0.966 | 0.966 | 0.970 | 0.999 | 0.987 |
| 2 threads, against round 2, gcc | 0.933 | 0.944 | 0.962 | 0.970 | 0.992 | 0.999 |
| **2 threads, against PyTorch, clang** | **1.097** | **1.001** | **0.993** | **1.030** | **1.124** | **1.102** |
| **2 threads, against PyTorch, gcc** | **1.106** | **0.992** | **0.948** | **1.024** | **1.096** | **1.108** |

Round 2 against itself: 0.987 to 1.014. No thread was tied to a core.

So Scepter matches or slightly beats PyTorch from 256 up, at 4 threads, on Kaggle. It is slower at 128, and from 1,024 to 2,048 with 2 threads.

### Where the time goes

Of what the processor can do at most, measured with multiplications alone (124 GFLOP/s with 2 threads, about 126 with 4), threads tied, before round 5:

| | 256 | 512 | 1024 | 2048 |
| --- | --- | --- | --- | --- |
| Scepter, 2 threads | 87% | 86% | 88% | 88% |
| PyTorch, 2 threads | 88% | 88% | 90% | 93% |
| Scepter, 4 threads | 87% | 88% | 90% | 91% |
| PyTorch, 4 threads | 86% | 83% | 93% | 93% |

91 to 98% of Scepter's time is the innermost loop, 1 to 4% copying, 0.5 to 5% waiting. With all its data in the first-level cache that loop reaches 99% of the peak; with 2 threads and matrices from 512 on 89 to 90%.

The peak is another one than in [kaggle-matmul-cause.md](kaggle-matmul-cause.md) (174 GFLOP/s there): these machines run at another clock on another day, 1.95 GHz here. So percentages of the two files cannot be compared, only ratios to PyTorch in
the same round.

### 128 x 128, threads tied to cores

| microseconds | 1 thread | 2 threads | 4 threads |
| --- | --- | --- | --- |
| Scepter | 59 | 44 | 43 |
| PyTorch | 66 | 37 | 37 |

The ratios to PyTorch in the same round: 0.91, 1.17 and 1.16. (Without tying, in round 5: 1.10 with 2 threads, 1.15 with 4.) So alone, Scepter is 9% faster. With 2 threads it gains 1.34 times, PyTorch 1.76 times. Of the additional time of all threads 56% are the innermost loop, which falls from 90% to 70% of the peak, 28% waiting, mostly for the begin and the end
of two loops, and the rest copying. Most likely each core needs what the other one has just copied; nobody has shown that yet.

## The other processor: an i3-1215U

At home, the same kernels, against round 2 in the same round, 60 rounds each (2026-12-29). Version 0.6 reads the left matrix where it is there at every size.

| | 4 threads | 6 threads | 8 threads |
| --- | --- | --- | --- |
| 1536 | 0.931 (0.921 to 0.950) | 0.940 (0.917 to 0.951) | 0.934 (0.916 to 0.959) |
| 2048 | 0.982 (0.967 to 0.989) | 0.982 (0.959 to 0.994) | 0.978 (0.960 to 0.988) |
| round 2 against itself | 0.993 to 1.005 | 0.985 to 1.008 | 1.005 to 1.006 |

With the rule for the Xeon (a copy above 1,024) 2,048 was 2% slower there with 8 threads (100 rounds: 1.019, 1.008 to 1.023). That is why the rule asks for the size of the cache.

Another day, or another machine of the same kind, moves all ratios by up to 4%, as the first row of round 3 shows.
