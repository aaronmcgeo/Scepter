# Tokenizer

A language model reads numbers. The tokenizer turns text into them and back, and it has to do that exactly like the one the
model was trained with: one different number, and the model reads something else.

```python
from orb.io import gguf
from orb.text import bpe

match gguf.read("model.gguf"):
    case Err(e):
        print(e)
    case Ok(g):
        match bpe.from_gguf(g):
            case Err(e):
                print(e)
            case Ok(t):
                tokens = t.encode("Hello, world!")
                print(tokens)  # [9906, 11, 1917, 0] for Llama 3
                print(t.decode(tokens))
```

| Method | Does |
| --- | --- |
| `encode(text)` | text to tokens; control tokens written in it, like `<\|im_end\|>`, count as such |
| `encode_plain(text)` | the same, but they are ordinary characters: for text from somebody else |
| `encode_prompt(text)` | with the tokens for the start and the end that the model wants |
| `decode(tokens)` | tokens to text; bytes that are no characters become `�` |
| `stream()` | an object with `put(token) -> str` and `finish() -> str`, for output that appears word by word |
| `id("<\|im_end\|>")` | the number of a token, or -1 |

`bpe.from_json(text)` reads a `tokenizer.json`. Both return an error E0607 for a tokenizer that is damaged or not supported.

| Family | Rules | Supported |
| --- | --- | --- |
| Llama 3 | up to three digits together; a word that is a token is not cut | yes |
| Qwen2 | single digits; the normal form NFC first | yes |
| SmolLM2 | single digits, cut out before everything else | yes |
| Granite 3 (GPT-2) | digits together | yes |
| MiniCPM, and files of Llama 2 (SentencePiece) | characters instead of bytes; what has no token becomes bytes | yes |

## How it works

1. Added tokens like `<|im_end|>` are found first, the longest one wins.
2. The rest is cut into words. Every family has a regular expression for this; here it is a small program
   (`orb/text/pretokenize.scep`) that cuts in the same places.
3. A word is cut into its bytes. Two neighbours become one token if there is a merge for them; the merge that was learned
   first goes first. A heap finds it, so a word of 100,000 letters is no problem.
4. A word and its tokens are remembered. When 8,192 words are there, they become the older half, and what is not used again is
   forgotten with the next change.

Which characters are letters, digits and blanks is in `orb/text/unicode_data.scep`. `tools/unicode_tables.py` writes it from
the answers of `tokenizers` itself, because Python has an older Unicode version.

SentencePiece works differently: a space becomes `▁`, one more is put in front of the text, and tokens are put together from characters. A GGUF
file has only a score for each token; the merges follow from the scores. `decode` leaves out the space in front of the first word.

## Chat templates

```python
from orb.text import chat_template

match chat_template.recognize(g.text("tokenizer.chat_template", "")):
    case Some(c):
        messages = [chat_template.Message("user", "Hi!")]
        text = c.render(messages, True, "24 Dec 2026")
        tokens = c.encode(t, messages, True, "24 Dec 2026")
    case Nothing:
        print("unknown template")
```

A model file has its template as a program in the language Jinja. Scepter does not run it. It knows the templates of the
families above and recognizes them; tools are not supported. The template of Llama 3 also starts with `<|begin_of_text|>`: here
`encode_prompt` adds it.

## Tests

`python tasks.py llm-test --only tokens` compares with `tokenizers` and `transformers`:

- 5,000 texts (tests/llm/tokenizer/texts.json: English, code, 12 more groups of languages, emoji, blanks, control tokens, marks
  in the wrong order), with the real vocabularies of the five families, from the GGUF file and from tokenizer.json:
  every token is the same, and so is the decoded text.
- Every character of Unicode that is in use, in three surroundings: 3.1 to 3.8 million tokens per family, all the same.
- Where the texts are cut, because a wrong cut does not always change the tokens: over 1 million words per family.
- 300 conversations per family (MiniCPM comes without a template), written like `apply_chat_template` does, and cut into the same tokens. Control tokens inside of a
  message stay text.
- Damaged tokenizers and text that is not UTF-8: an error or a result, no crash.

SmolLM2 has no token for 21 bytes, for example the control character 4. `tokenizers` leaves them out, and so does Scepter: such
a text does not come back whole.

## Speed

One thread, laptop (i3-1215U), release build. Best of 5 for Scepter, which starts without known words, and best of 6 for
`tokenizers` 0.23.3 (`encode_batch_fast`), which may keep them. Lowest and highest of three rounds:

| Text | Scepter | `tokenizers` |
| --- | --- | --- |
| The documentation of Scepter, 0.4 MB | 10 to 18 ms | 125 to 161 ms |
| The 5,000 test texts, 0.7 MB | 16 to 35 ms | 187 to 255 ms |

That is 6 to 15 times as fast. `tokenizers` can do much more: train, and work with every tokenizer there is. Loading from a GGUF file takes
about 0.2 s for Llama 3, 0.1 s for Qwen2 and 0.04 s for SmolLM2.
