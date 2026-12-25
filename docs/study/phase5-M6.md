# Phase 5, M6: let the small one guess

**The idea.** Imagine a professor and a student writing a text together. The professor is slow. The student writes the next five words quickly,
and the professor reads them in one go: "right, right, right, no: here it goes on like this". Checking is much faster than writing. In the
end every word is the professor's.

**Why it works on a small laptop.** For every token the processor waits for the weights: 1 GB from memory at 18 GB a second. When it has them in its
cache, multiplying them with one token or with five is almost the same. So five tokens cost not five times as much, but about 1.6 times.

**In C terms.** `for (row of weights) for (token) y[token][row] = dot(row, x[token])` instead of the loops the other way round. The inner loop finds the row in
the cache (`sct_dots8` in `runtime/tensor/sct_quant.c`), and it is unpacked only once.

**Exactly the same text.** Floating point numbers are rounded after every step, so `(a + b) + c` is not always `a + (b + c)`. The fast kernel for
many tokens adds up in another order than the one for a single token. That is a difference in the seventh digit, and once in some thousand
tokens it would make another word the likeliest. So up to 8 tokens use the arithmetic of a single one. Then the bits are the same, and there is nothing
left to argue about.

**How many words to guess?** Expected gain against cost. If each guess is right with probability 0.8, five guesses in a row are all right with 0.33. At
some point one more is not worth its price. The code is five lines in `Guesser.run`.

**Four surprises.**

- My first test was green and worthless. The very small models are all of the same size, so guessing never pays, and the program was clever enough not to
  guess. "The same text" was true, because nothing had happened. A chi-square of exactly 0 gave it away. Now the test forces guesses and insists
  that some were wrong.
- The exact arithmetic was not slower. For 3 or 4 tokens it is faster than the "fast" kernel, which first has to rearrange the weights.
- A model cannot guess for itself with half its layers. Take out every second layer, and one guess in six is right.
- Early exit sounds as good as guessing. The 1.7B model gets 1.36 times as fast, and 7 of 10 tokens are wrong. An idea is worth as much as its
  measurement.

## Three things to try

1. Start the chat with `--draft`, ask for a list of the months, and then for a list of invented names. `/stats` says how many guesses were right. Why the
   difference?
2. In `stdlib/orb/llm.scep`, set `_CHECK` to 0.0 and then to 1.0. How many tokens are guessed now, and what happens to the speed?
3. In `Sampler.checked`, always return the guess. The text still looks fine. Which test notices, and what exactly is wrong with the text?
