# Demos

`python examples/ai/get_data.py` downloads Tiny Shakespeare (1.1 MB, public domain) and MNIST into
`examples/ai/data/`. The first demo needs no data.

## Three spirals: `mlp_synthetic.scep`

`scepter run --release examples/ai/mlp_synthetic.scep`

Which arm of a spiral does a point lie on? 3,000 points to learn from, 1,000 others to test.

| Epoch | Loss | Right on test points |
| --- | --- | --- |
| 4 | 0.2546 | 0.916 |
| 8 | 0.0876 | 0.974 |
| 12 | 0.0544 | 0.983 |
| 16 | 0.0411 | 0.972 |
| 20 | 0.0301 | 0.991 |

## Handwritten digits: `mlp_mnist.scep`

`scepter run --release examples/ai/mlp_mnist.scep`

A network 784-256-128-10 on 60,000 images of digits.

| Epoch | Loss | Right on the 10,000 test images | Seconds |
| --- | --- | --- | --- |
| 1 | 0.2781 | 0.9607 | 0.7 |
| 2 | 0.1058 | 0.9662 | 0.6 |
| 3 | 0.0704 | 0.9749 | 0.6 |

## A small GPT: `tiny_gpt.scep`

`scepter run --release examples/ai/tiny_gpt.scep -- --steps 1000`

It reads Shakespeare one character at a time and learns to guess the next one. 4 layers, 6 heads, size 192,
128 characters of context: 1,829,376 parameters. One step looks at 16 pieces of text.

| Step | Loss (average of the last 100) | Loss on text it never saw |
| --- | --- | --- |
| 100 | 2.8680 | 2.5390 |
| 200 | 2.4755 | 2.4321 |
| 300 | 2.3210 | 2.2500 |
| 400 | 2.1035 | 2.0929 |
| 500 | 1.9580 | 2.0150 |
| 600 | 1.8543 | 1.9238 |
| 700 | 1.7738 | 1.8759 |
| 800 | 1.7115 | 1.8360 |
| 900 | 1.6723 | 1.7970 |
| 1000 | 1.6445 | 1.7787 |

Guessing blindly among 65 characters would give ln(65) = 4.17. Tensors never took more than 142 MB (206 MB in v0.3.0,
with the same losses). How long a step takes: [bench/history.md](../bench/history.md).

What it writes after "ROMEO:" (temperature 0.8):

```text
ROMEO:
I sir-sir anot, for hear much men?

HAxed is of honour, my wifend to-damman?

Secould Hext with not of all thee.

QUEEN, before Repeene are fore.

PAULINA:
Here's he scongs: pitying, and the the his
Mark, betway's crece buseight: as lets;
And hath thing good to this he perdeece exid,
I may, or king mistern tome sispedering.

ESCALUS:
He stoo here life, lord, sees, not thee was fen a me?

GLOUCESTER:
O, thy let mond so, they with state, so more is with
him some reary him the plainsuit their thus
```

The words are often invented, but it has learned names in capitals, line lengths and how a play looks.
Options: `--steps --layers --size --heads --context --batch --write --text --save --device`.

## On the GPU

`scepter run --release examples/ai/tiny_gpt.scep -- --device gpu`; for the other two, `-- gpu`. Without a usable GPU they
print a warning and use the CPU. `--gpu-report` shows what ran there.

All three were trained on both devices on 2026-12-23 (Intel UHD Graphics of an i3-1215U):

| Demo | Operations on the GPU | Left to the CPU | Copied | Results |
| --- | --- | --- | --- | --- |
| Three spirals | 39,055 | 0 | 0 bytes | every printed number is the same as on the CPU |
| Digits, 3 epochs | 88,485 | 0 | 0 bytes | loss 0.0699 instead of 0.0704, the same 0.9749 in the end |
| GPT, 1,000 steps | 902,697 | 0 | 0 bytes | every loss in the table above is the same, and so is the text |

The GPU is not the faster one here: an epoch of digits takes 1.0 s on it and 0.6 s on the CPU. Why: [gpu.md](gpu.md).
