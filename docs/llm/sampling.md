# Choosing the next token

A model does not say what comes next. It gives every token a number, and something has to choose.

| Option | Default | |
| --- | --- | --- |
| `temperature` | 0.7 | below 1, likely tokens become likelier; above 1, the choice gets wilder. 0 always takes the likeliest |
| `top_k` | 40 | only the 40 likeliest tokens. 0: all |
| `top_p` | 0.95 | only the likeliest tokens that have this probability together. 1: all |
| `min_p` | 0 | only tokens with at least this part of the likeliest one's probability |
| `repeat_penalty` | 1 | above 1, tokens that are in the text already become less likely |
| `seed` | 0 | the same seed gives the same text |
| `max_tokens` | 512 | the longest answer |

They work in this order: repeat penalty, temperature, top-k, top-p, min-p. The order and the exact meaning are those of Hugging
Face `transformers`, and `python tasks.py llm-test --only model` compares 128 combinations with it.

- The same seed on the same computer gives the same answer. Another processor rounds differently, so it can choose another token
  when two are almost equally likely.
- Two equally likely tokens: the one with the smaller number comes first.
- The repeat penalty counts the whole text, also the question and the tokens that end a message. Values above 1.2 can keep a model
  from ending its answer.

```python
from orb.llm import sample

options = sample.Options(temperature=0.8, top_k=0, top_p=0.9, seed=7)
```
