# Study note P45-M9: measuring honestly on a laptop

Code: [compare.py](../../bench/compare.py). Results: [history.md](../../bench/history.md).

## The idea

"Is the new version slower than the old one?" sounds easy: time both. But the same program took 50 ms at noon, 100 ms at
three and 230 ms at five. Whoever compares today's number with yesterday's measures the laptop, not the program.

## Step by step

1. Build the old version again, from its tag, and the new one.
2. Run them in turns, in random order, together with PyTorch: old, PyTorch, new, old ...
3. Yes, **old twice**. If the old one is not as fast as itself, the difference is noise. This is the **control**.
4. Per round, divide new by old. Then take the median of the rounds: one disturbed round does not matter.
5. Too much noise in the control? More rounds, up to three times as many. All timings count.

## Key ideas

- **Decide the rules before you see the result.** "Run it again until it looks good" is cheating, also when nobody means
  to. The rule for more rounds looks only at the control, never at the new version.
- **The order matters.** At first everything took turns in a fixed order. Then the old version always ran right after
  PyTorch, on a chip that PyTorch had just heated.
- **Compare with the real opponent.** PyTorch uses its own fast attention here. What we could not measure
  (`torch.compile`), the results say in plain words.
- **A ratio can lie.** In Linux CI Scepter "beats" C twofold in `matmul2d`. The C version just has an unlucky memory
  layout on that machine. With the same layout they are equal.

## What went wrong

- The tool gave two programs called `matmul` the same name, and one overwrote the other. It would have been quiet about it
  if one of them did not print something strange. So now it keeps strange output, and fails.
- The laptop ran on battery for a while, then at half speed. Now benchmarks refuse to start on battery.

## Three things to try

1. Start `python bench/compare.py --only c --runs 5` and play a video. Look at "against itself".
2. Set `MORE = 1` and run it twice. How much do the two tables differ?
3. Slow something down on purpose: put a `sct_t_copy` into `sct_t_matmul`. Which rows fail?
