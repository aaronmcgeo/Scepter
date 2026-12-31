# Speed in version 0.7

What was tried, what it brought, and what it did not. Laptop: i3-1215U (2 fast cores with two threads each, 4 slow ones), 8 GB, Windows 11, on mains power, nobody working on it. A virus scanner and an editor were open.
All ways take turns in random order, and one of them runs twice, as a control. A measurement that ends on battery is thrown away, whatever it says, and made again.

## Is Llama 3.2 1B slower at reading than in v0.5.0? No

After v0.6.0 one of two races said 9% slower. 40 rounds against v0.5.0 (2026-12-31, `python bench/phase6_5/reading.py`), in brackets the 95% range of the median:

| Settings | What | Times as fast as v0.5.0 | v0.5.0 against itself |
| --- | --- | --- | --- |
| from `scepter tune`, first race | reading | 0.999 (0.996 to 1.000) | 1.000 (0.996 to 1.005) |
| from `scepter tune`, first race | writing | 1.007 (1.006 to 1.010) | 0.999 (0.996 to 1.001) |
| from `scepter tune`, second race | reading | 1.024 (1.018 to 1.029) | 0.999 (0.994 to 1.004) |
| from `scepter tune`, second race | writing | 1.006 (1.005 to 1.010) | 1.000 (0.997 to 1.003) |
| built in | reading | 1.007 (1.002 to 1.011) | 1.000 (0.996 to 1.005) |
| built in | writing | 0.999 (0.996 to 1.000) | 1.000 (0.999 to 1.002) |

The 9% did not come back in 40 rounds. What slowed down that one race is not known.

- In the first race with settings from `scepter tune`, it chose 8 threads for reading for both versions. In the second one it chose 6 for v0.5.0 and 8 for the new version (a virus scanner was busy when it began), so that race compares the settings too, not only the code.
- That race was made twice because the charger was pulled out during the first session, shortly after this part of it. The part with the built-in settings, which came next, ran partly on battery. It does not count (it said 1.014 for reading and 1.000 for writing) and was made again; the table has the second one.

## Tried, didn't help

### Loops and jump targets at round addresses

`fannkuch` was 9% slower in v0.6.0 although not one instruction had changed: its code stood at another address. Is there a rule for all programs that makes them independent of that? A rule was to be kept only if
all nine programs together get faster and none gets slower. Nine rules were raced, 40 rounds each (`python bench/phase6_5/placement.py`). Time compared with today, below 1 is faster:

| Rule | All programs | Best | Worst |
| --- | --- | --- | --- |
| functions at 32 bytes | 1.006 | `fib` 0.982 | `binary_trees` 1.024 |
| functions at 64 | 1.003 | `matmul2d` 0.982 | `binary_trees` 1.035 |
| loops at 32 | 1.004 | `binary_trees` 0.988 | `matmul2d` 1.026 |
| loops at 64 | 0.986 | `fib` 0.888 | `matmul2d` 1.032 |
| functions at 64, loops at 32 | 1.000 | `matmul2d` 0.977 | `word_freq` 1.019 |
| jump targets at 16 | 1.008 | `nbody` 0.996 | `binary_trees` 1.043 |
| jump targets at 32 | 0.998 | `fannkuch` 0.949 | `word_freq` 1.024 |
| cold parts apart | 1.001 | `fannkuch` 0.983 | `word_freq` 1.015 |
| cold parts apart, functions at 64 | 0.997 | `matmul2d` 0.938 | `binary_trees` 1.035 |
| **today against itself** | 1.000 | `matmul2d` 0.978 | `binary_trees` 1.011 |

There the system chose the core. The two that were clearly faster for `fannkuch`, the reason for all this, and the splitting off of cold parts were raced again, tied to one core, 40 rounds each (`--rules "loops 64; jump targets 32; cold parts apart"` with `--core 2` and `--core 5`):

| Rule | Fast core: all | Best | Worst | Slow core: all | Best | Worst |
| --- | --- | --- | --- | --- | --- | --- |
| loops at 64 | 0.978 | `fib` 0.886 | `mandelbrot` 1.013 | **1.083** | `matmul2d` 0.987 | **`fib` 1.429** |
| jump targets at 32 | 0.997 | `fannkuch` 0.977 | `word_freq` 1.014 | 0.992 | `fannkuch` 0.940 | `fib` 1.003 |
| cold parts apart | 0.999 | `fib` 0.993 | `word_freq` 1.011 | 1.000 | `nbody` 0.993 | `word_freq` 1.005 |
| **today against itself** | 0.997 | `matmul2d` 0.983 | `word_freq` 1.024 | 1.000 | `nbody` 0.995 | `matmul2d` 1.006 |

- **Loops at 64 bytes: no.** On a fast core `fib` is 11% faster and `fannkuch` 4%. On a slow one `fib` is 43% slower, `fannkuch` 27% and `binary_trees` 12%. A race in which the system chooses the core mostly shows the fast ones. The reason is probably
  that a slow core takes longer for the padding, which stands in the way of the program; that was not looked at.
- **Jump targets at 32 bytes: not now.** `fannkuch` was 2 to 6% faster in all three races, but on a fast core all nine together were not faster than today is than itself. It needs an option of LLVM that is not documented, and only one of the
  supported linkers was tried. It is the only rule that is worth another try, with more programs.
- **The rest** brought nothing for all programs together beyond the noise. Single programs were faster (`matmul2d` 0.938 with cold parts apart and functions at 64) and others slower with the same rule (`binary_trees` 1.035).

`fannkuch` itself takes 1.03 times as long as in v0.5.0 in the last race (20 timings; v0.5.0 against itself: 1.01). In v0.6.0 it was 1.09.

## What a race cannot see

`python tasks.py bench-compare` raced v0.6.1 against the working tree on the day after that release. Every program except `fannkuch`, which is raced against v0.5.0, was the same one, byte for byte without the time of the build. All the same one row of 30 failed: a product of two 256 x 256
matrices with 6 threads, 0.11 ms long, "7% slower". The 29 rows between the two equal programs went from 0.95 to 1.07. So a difference of 5% in a single short row means nothing before it is raced again. The tool now looks whether both programs are the same, says so in the table, and does not call such a row slower.
