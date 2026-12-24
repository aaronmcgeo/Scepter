# Phase 5, M2: the tokenizer

**The idea.** A model has a list of about 100,000 pieces of text, and every piece has a number. To cut `lower` into pieces,
start with its bytes `l o w e r` and look at all neighbours. The pairs that may be glued together are in a list, in the order in
which they were learned from a lot of text. Glue the pair that is highest in the list, look again, stop when nothing fits.

**In C terms.** The pieces are a linked list in arrays (`next[i]`, `previous[i]`), as in a program without `malloc`. The possible
pairs are in a heap, ordered by `rank << 32 | place`: one number that compares first by rank and then from left to right. When a
pair is taken from the heap, its two pieces may be gone already. Nobody removes old pairs from the heap; they are checked when
they come out (`_merge` in `stdlib/orb/text/bpe.scep`).

**Why `Ġ`?** The answer to the question from M1: a vocabulary is a text file, and a space or a byte like 0x80 cannot be written
in it well. So each byte has a printable character that stands for it. `Ġ` is the space.

**Three surprises.**

- `tokenizers` knows more letters than Python (its Unicode version is newer) but fewer accents (another part of it is older). The tables
  therefore come from asking `tokenizers` about every character.
- A test that compares only tokens missed a planted mistake: the word was cut in the wrong place, and the tokens were the same.
  Now the cuts are compared as well.
- 100,000 accents in a row made the first version slow (each one moved past all the others). Sorting them fixed it.

## Three things to try

1. Encode `"strawberry"` with each of the three tokenizers. How many tokens are there, and why is it hard for a model to count
   the letters?
2. Encode `"  hello"` and `" hello"`. Where does the last space go? (`next` in `pretokenize.scep`, the last lines.)
3. Encode a sentence in English and the same one in Tamil. Which needs more tokens? What does this mean for a context of 2,048
   tokens?
