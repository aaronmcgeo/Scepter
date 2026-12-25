# Model files

```sh
scepter model-info model.gguf
```

prints what is in a file: architecture, parameters, formats, context, license, and the memory it needs.

```python
from orb.io import config, gguf

match gguf.read("model.gguf"):
    case Err(e):
        print(e)  # E0604: unsupported tensor type ...
    case Ok(g):
        w = g.tensor("blk.0.attn_q.weight")  # Tensor[packed, ...]: a view of the file
        print(w.format(), w.size(0))  # q4_k 2048
        x = w.to_f32()  # ordinary numbers
        print(g.text("general.name", "?"))
```

| Module | Reads |
| --- | --- |
| `orb.io.gguf` | GGUF versions 2 and 3, little-endian: `read(path)` |
| `orb.io.safetensors` | `.safetensors`, and `.safetensors.index.json` for a model in several files: `read(path)` |
| `orb.io.config` | sizes and constants of a language model: `from_gguf(g)`, `from_json(text)` |
| `orb.io.json` | JSON: `parse(text)` |

Formats of the numbers: [docs/quantization.md](../quantization.md). Models that are tested: [models.md](models.md).

## Nothing is copied

A file is mapped into memory. The system reads a page when something looks at it and may drop it again, so opening a
model takes milliseconds and almost no memory. A weight is a view of the file. The file is closed when the last view is
gone; there is nothing to close by hand. Changing a weight copies it, and the file stays as it is.

Opening a file with a debug build, on the laptop (i3-1215U), best of 5, the file already in the system's cache:

| File | Size | Time | Memory |
| --- | --- | --- | --- |
| Llama-3.2-1B-Instruct-Q4_K_M.gguf | 808 MB | 47 ms | 7.4 MB |
| qwen2.5-0.5b-instruct-q4_k_m.gguf | 491 MB | 39 ms | 5.5 MB |
| SmolLM2-135M-Instruct-Q8_0.gguf | 145 MB | 11 ms | 1.7 MB |
| Qwen2.5-0.5B-Instruct, safetensors | 988 MB | 3.4 ms | 0.6 MB |

From run to run the first row was between 41 and 50 ms. Most of the time goes to walking over the words of the vocabulary. The first time after a restart was not measured.

## Errors

A file can come from anywhere, so every count and position in it is checked before it is used. `read` never stops the
program; it returns `Err` with one of these:

| Code | Meaning |
| --- | --- |
| E0601 | the file cannot be opened |
| E0602 | not a model file, or a version or byte order that is not supported |
| E0603 | the file is damaged; the message says where |
| E0604 | a tensor has a format that is not supported |
| E0605 | the architecture is not supported (`llama`, also SmolLM2, and `qwen2` are; in GGUF files also `granite`, `granitemoe` and `minicpm`) |
| E0606 | the configuration makes no sense or is incomplete |
| E0607 | the tokenizer is damaged or not supported ([tokenizer.md](../tokenizer.md)) |
| E0608 | a tensor is missing or has the wrong shape ([README.md](README.md)) |

`python tasks.py llm-test` compares both readers with the reference ones and reads 1,000 damaged files.
