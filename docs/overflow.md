# Whole numbers that do not fit

An `i64` ends at 9,223,372,036,854,775,807, an `i32` at 2,147,483,647, and a `u8` at 255. What happens after that depends on how the program is built:

| | A result that does not fit |
| --- | --- |
| `scepter run prog.scep` | stops the program with **E0503**, and shows the place |
| `--release` | **wraps**: it starts again from the other end, without a message |
| `--release --overflow-checks` | stops the program with **E0503**, and the program is still fast |

```sh
scepter run prog.scep --release --overflow-checks
scepter build prog.scep --release --overflow-checks -o prog
```

Rust has the same switch, under the same name. Take it when a wrong number is worse than a slower program: money, sizes, counters, anything that comes from outside.

## What it costs

Measured on an i3-1215U with clang and the LLVM back end, 2026-12-28, on mains power: 15 runs of each program, taking turns, each loop 40 times in a run. The numbers are medians, with the fastest and the slowest run in brackets.
[The program](../bench/phase6/overflow.scep), [the script](../bench/phase6/overflow.py). The last two columns are what the flag would cost if it only put a check behind every operation, as in a build without `--release`.

On a fast core:

| Loop | wraps, µs | `--overflow-checks`, µs | Ratio | a check behind every operation, µs | Ratio |
| --- | --- | --- | --- | --- | --- |
| sum | 334 (311 to 547) | 376 (364 to 618) | 1.12 | 494 (481 to 760) | 1.48 |
| sum_in_cache | 46 (45 to 65) | 100 (99 to 116) | 2.16 | 263 (262 to 354) | 5.67 |
| dot | 755 (733 to 1084) | 783 (765 to 1165) | 1.04 | 872 (805 to 1214) | 1.16 |
| dot_in_cache | 229 (225 to 237) | 229 (226 to 240) | 1.00 | 405 (396 to 497) | 1.77 |
| dot_false_alarms | 228 (222 to 233) | 894 (890 to 964) | 3.92 | 393 (393 to 478) | 1.73 |
| scale_and_add | 1474 (1435 to 2231) | 1558 (1505 to 2331) | 1.06 | 1505 (1464 to 2470) | 1.02 |
| matmul | 1822 (1791 to 1991) | 2580 (2371 to 3367) | 1.42 | 3989 (3918 to 6441) | 2.19 |
| matmul_f64 | 1114 (1104 to 1167) | 1079 (1070 to 1246) | 0.97 | 4611 (4537 to 7234) | 4.14 |
| collatz | 351 (344 to 368) | 410 (405 to 443) | 1.17 | 392 (390 to 452) | 1.12 |
| sum_with_two_huge | 458 (448 to 599) | 500 (492 to 612) | 1.09 | 566 (561 to 698) | 1.24 |

On a slow core, which has narrower vectors:

| Loop | wraps, µs | `--overflow-checks`, µs | Ratio | a check behind every operation, µs | Ratio |
| --- | --- | --- | --- | --- | --- |
| sum | 561 (556 to 637) | 661 (658 to 673) | 1.18 | 903 (897 to 967) | 1.61 |
| sum_in_cache | 90 (90 to 90) | 275 (275 to 275) | 3.06 | 674 (674 to 690) | 7.51 |
| dot | 1030 (1016 to 1248) | 1047 (1038 to 1102) | 1.02 | 1113 (1100 to 1209) | 1.08 |
| dot_in_cache | 624 (622 to 636) | 714 (704 to 720) | 1.14 | 798 (791 to 807) | 1.28 |
| dot_false_alarms | 623 (622 to 626) | 1757 (1753 to 1761) | 2.82 | 794 (791 to 800) | 1.28 |
| scale_and_add | 1656 (1618 to 2042) | 2083 (2056 to 2261) | 1.26 | 1684 (1645 to 1904) | 1.02 |
| matmul | 4916 (4899 to 4932) | 7693 (7665 to 7722) | 1.57 | 7079 (7055 to 7140) | 1.44 |
| matmul_f64 | 1965 (1956 to 2024) | 1987 (1984 to 1992) | 1.01 | 7760 (7749 to 10685) | 3.95 |
| collatz | 413 (406 to 418) | 626 (624 to 628) | 1.51 | 585 (583 to 588) | 1.42 |
| sum_with_two_huge | 628 (620 to 722) | 734 (724 to 753) | 1.17 | 909 (905 to 931) | 1.45 |

- **sum**: `for x in xs: t += x` with 1,000,000 `i64`. **dot**: `t += xs[i] * ys[i]`. **in_cache**: the same with 2,000 numbers, 500 times. There nothing waits for the memory, and only the arithmetic counts.
- **dot_false_alarms**: all numbers in `xs` have more than 32 bits, so every product looks dangerous and none is. The loop runs twice, and that is the worst case: 3 to 4 times as long, and slower than plain checks.
- **scale_and_add**: `out[i] = xs[i] * 3 + ys[i]`. A loop that writes into a list looks at its numbers first and calculates again, so plain checks are a little faster here.
- **matmul**: 200 × 200 `i64` in flat lists, `c[i * n + j] += x * b[k * n + j]`. **matmul_f64**: the same with `f64`, where only the indices are whole numbers; they are proven once and cost nothing.
- **collatz**: a `while` loop, which no compiler makes vectors of. It has plain checks in both columns.
- **sum_with_two_huge**: the sum with two numbers near the end that look dangerous and are not.

## How it works

A check behind every `+` is a way out of the loop, and a loop with such a way out cannot work on several numbers at a time. So innermost loops that count up get a second copy without them
([overflow.rs](../compiler/scepter-vizier/src/overflow.rs)):

1. **Indices are proven once.** `i * n + k` grows evenly with `i`. If the first and the last value fit, all of them do, so that is looked at before the loop.
2. **Everything else leaves a mark.** Each lane of a vector collects one bit if a result *may* not fit. For a sum it collects how large the numbers are, and `start + count * size` has to fit.
3. **The marks are looked at after every piece of the loop**, 65,536 iterations. If there is one, the variables get the values back that they had before the piece, and a copy of the loop with a check behind every operation goes on from there. It finds the exact line and column, or it finds that all is well.
4. **A loop that writes into a list** runs each piece twice, 2,048 iterations at a time: first without writing, to collect the marks, then with it. So no number that did not fit can ever be seen, neither in a list nor in what an `if` decided.

A mark is only a suspicion. A product of two `i64` gets one as soon as one of them has more than 32 bits. That costs time and never changes a result.

`python tools/overflow_test.py` compares 31 kinds of loops with random numbers against the program without `--release`: the output, the error and its place have to be the same.

## What is not checked

- **Tensors and `vec`** wrap, with and without the flag. Their numbers are nearly always floats.
- Loops that the compiler makes no vectors of (`while`, a `break` in the middle, calls of functions) are checked too, just not as fast.
- `f32` and `f64` have no overflow of this kind: they become `inf`.
