"""Download the data of the demos into examples/ai/data/ (not part of the repository).

- Tiny Shakespeare: 1.1 MB of plays, public domain (Andrej Karpathy's char-rnn).
- MNIST: 70,000 handwritten digits, turned into one safetensors file.
"""

from __future__ import annotations

import gzip
import sys
import urllib.request
from pathlib import Path

DATA = Path(__file__).resolve().parent / "data"
TEXT = "https://raw.githubusercontent.com/karpathy/char-rnn/master/data/tinyshakespeare/input.txt"
MNIST = "https://ossci-datasets.s3.amazonaws.com/mnist/"


def get(url: str) -> bytes:
    print("downloading", url)
    with urllib.request.urlopen(url, timeout=60) as r:
        return r.read()


def mnist() -> None:
    import numpy as np
    from safetensors.numpy import save_file

    out = {}
    for part, name in (("train", "train"), ("test", "t10k")):
        images = gzip.decompress(get(f"{MNIST}{name}-images-idx3-ubyte.gz"))
        labels = gzip.decompress(get(f"{MNIST}{name}-labels-idx1-ubyte.gz"))
        out[f"{part}.x"] = np.frombuffer(images, np.uint8, offset=16).reshape(-1, 784)
        out[f"{part}.y"] = np.frombuffer(labels, np.uint8, offset=8)
    save_file({k: np.ascontiguousarray(v) for k, v in out.items()}, DATA / "mnist.safetensors")


def main() -> int:
    DATA.mkdir(exist_ok=True)
    text = DATA / "tinyshakespeare.txt"
    if not text.exists():
        text.write_bytes(get(TEXT))
    if not (DATA / "mnist.safetensors").exists():
        try:
            mnist()
        except Exception as e:  # the demo with made-up data needs no download
            print(f"MNIST: {e} (mlp_synthetic.scep works without it)", file=sys.stderr)
            return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
