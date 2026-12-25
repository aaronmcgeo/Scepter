# Quantization

Large models are stored with 4 to 8 bits per number instead of 16 or 32. A row of a tensor is cut into blocks, and
every block has a scale of its own. Scepter reads the formats of GGUF files as they are, bit for bit. In a program they
are `Tensor[packed, ...]`: one type for all of them, because a file mixes formats and the file decides which.
`x.format()` gives the name, `x.to_f32()` the numbers. Language models multiply with packed tensors as they are; other operations need `to_f32()`.

| Format | Numbers in a block | Bytes | Bits per number |
| --- | --- | --- | --- |
| `f32` | 1 | 4 | 32 |
| `f16`, `bf16` | 1 | 2 | 16 |
| `q8_0` | 32 | 34 | 8.5 |
| `q6_k` | 256 | 210 | 6.6 |
| `q5_1`, `q5_0` | 32 | 24, 22 | 6, 5.5 |
| `q4_1`, `q4_0` | 32 | 20, 18 | 5, 4.5 |
| `q4_k` | 256 | 144 | 4.5 |

"Q4_K_M" is not a format but a mixture: mostly `q4_k`, with `q6_k` where precision matters most. Rows that are not
made of 256 numbers fall back to `q5_0`, `q4_1` or `q8_0`; the files of small models are full of these.

## The blocks

Scales are f16, little-endian. `d` is the scale, `m` the minimum, `q` a stored number.

```text
q8_0   | d | q0 q1 ... q31 (int8) |                     x = d * q
q4_0   | d | 16 bytes |                                 x = d * (q - 8)
q4_1   | d | m | 16 bytes |                             x = d * q + m
q5_0   | d | 4 bytes: fifth bits | 16 bytes |           x = d * (q - 16)
q5_1   | d | m | 4 bytes: fifth bits | 16 bytes |       x = d * q + m
```

In the 16 bytes, byte `i` holds number `i` in its lower half and number `i + 16` in its upper half.

```text
q4_k   | d | m | 12 bytes: 8 scales and 8 minima of 6 bits | 128 bytes |
       8 groups of 32 numbers. Group j: x = d * scale[j] * q - m * min[j]
       Two groups share 32 bytes: the first has the lower halves, the second the upper halves.

       12 bytes:  s0 s1 s2 s3   m0 m1 m2 m3   h0 h1 h2 h3
       scale[k]     = s[k] & 63              min[k]     = m[k] & 63
       scale[k + 4] = h[k] & 15 | s[k] >> 6 << 4      min[k + 4] = h[k] >> 4 | m[k] >> 6 << 4

q6_k   | 128 bytes: lower 4 bits | 64 bytes: upper 2 bits | 16 scales (int8) | d |
       16 groups of 16 numbers. Group j: x = d * scale[j] * (q - 32)
       In each half of 128 numbers, lower byte i holds numbers i and i + 64; upper byte i holds the
       bits of numbers i, i + 32, i + 64 and i + 96.
```

The plain code that unpacks them is in `runtime/tensor/sct_map.c`; the fast kernels are compared with it. It agrees with the `gguf` package on every number of
the test files (`python tasks.py llm-test`).

## Multiplying

`runtime/tensor/sct_quant.c` multiplies in whole numbers. A row of activations is rounded to 8 bits, 32 numbers with one scale:

```text
x = s * qx                 qx from -127 to 127, s = largest |x| / 127
weights * x  =  sum over blocks of  d * s * (sum over 32 of q * qx)      + m * (sum of x), for formats with a minimum
```

| | One token (writing) | Many tokens (reading a prompt) |
| --- | --- | --- |
| Intel, AMD with AVX-512 and VNNI | 8 blocks at a time | 16 rows of weights by 12 tokens, laid out for `vpdpbusd` |
| Intel, AMD with AVX-VNNI | 8 blocks at a time | 16 rows by 6 tokens, laid out for `vpdpbusd` |
| Intel, AMD with AVX2 | 8 blocks at a time, `vpmaddubsw` | 16 rows by 4 tokens |
| older x86-64 with SSE4.2 | 4 blocks at a time, `pmaddubsw` | 16 rows by 2 tokens |
| ARM, with `sdot` or without | 4 blocks at a time | 16 rows by 4 tokens |
| others | weights become f32, row by row | weights become f32, in blocks |

All seven formats have all of these. bf16 weights are widened to f32 in the registers.

## How good is it?

- **The kernels:** products with random weights of every format are at most 3e-7 (relative) from the plain ones, which multiply number by
  number. `python tasks.py llm-test --only small`.
- **The models:** the perplexity on WikiText-2 (pieces of 512 tokens, lower is better), `python tasks.py perplexity`:

| Model | Format | Pieces | Scepter | llama.cpp | Difference |
| --- | --- | --- | --- | --- | --- |
| SmolLM2-135M | bf16 | 100 | 18.9166 | 18.9185 | -0.01% |
| | Q8_0 | 100 | 18.9795 | 18.9987 | -0.10% |
| | Q4_K_M | 100 | 19.6047 | 19.6199 | -0.08% |
| Qwen2.5-0.5B | bf16 | 40 | 13.7565 | 13.7587 | -0.02% |
| | Q8_0 | 40 | 14.2498 | 14.2597 | -0.07% |
| | Q4_K_M | 40 | 14.7412 | 14.7449 | -0.02% |
| Llama-3.2-1B | Q4_K_M | 40 | 14.8802 | 14.8802 | 0.00% |

- **The texts:** the 32 likeliest tokens after 20 beginnings, compared with llama.cpp on the same file. Both round differently, so quantized
  models drift apart after some words; the perplexity says that neither is better.

| Model | bf16 | Q8_0 | Q4_K_M |
| --- | --- | --- | --- |
| SmolLM2-135M | 19 of 20 the same | 11 | 5 |
| Qwen2.5-0.5B | 19 of 20 the same | 13 | 11 |

The text is English, so this says nothing about other languages.
