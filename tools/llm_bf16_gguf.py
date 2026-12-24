"""A GGUF file with the bf16 weights of a safetensors file, for the same numbers in every engine.

    python tools/llm_bf16_gguf.py smollm2-135m      writes smollm2-135m-gguf/<name>-BF16.gguf

The metadata and the tokenizer come from the GGUF file of the same model that is there already. The
file stays next to the models; nothing of it goes into the repository.
"""

from __future__ import annotations

import sys
from pathlib import Path

import gguf
import numpy as np
from gguf import GGMLQuantizationType as Q
from gguf import GGUFReader, GGUFValueType
from llm_common import MODELS
from llm_tiny import LAYER, WHOLE
from safetensors import safe_open

SOURCES = {
    "smollm2-135m": "SmolLM2-135M-Instruct-Q8_0.gguf",
    "qwen2.5-0.5b": "qwen2.5-0.5b-instruct-q4_k_m.gguf",
}


def main(name: str) -> None:
    import torch

    folder = MODELS / f"{name}-gguf"
    old = GGUFReader(folder / SOURCES[name])
    arch = str(old.fields["general.architecture"].contents())
    heads = int(old.fields[f"{arch}.attention.head_count"].contents())
    groups = int(old.fields[f"{arch}.attention.head_count_kv"].contents())
    path = folder / f"{Path(SOURCES[name]).stem.rsplit('-', 1)[0]}-BF16.gguf"
    w = gguf.GGUFWriter(path, arch)
    for key, field in old.fields.items():
        if key.startswith("GGUF.") or key in ("general.architecture", "general.file_type"):
            continue
        kind = field.types[0]
        sub = field.types[-1] if kind == GGUFValueType.ARRAY else None
        w.add_key_value(key, field.contents(), kind, sub)
    w.add_file_type(gguf.LlamaFileType.MOSTLY_BF16)
    count = 0
    with safe_open(MODELS / name / "model.safetensors", "pt") as f:
        for key in f.keys():  # noqa: SIM118
            t = f.get_tensor(key)
            stem, kind = key.rsplit(".", 1)
            if stem in WHOLE:
                new = f"{WHOLE[stem]}.{kind}"
            else:
                _, _, i, part = stem.split(".", 3)
                new = f"blk.{i}.{LAYER[part]}.{kind}"
                if arch == "llama" and part in ("self_attn.q_proj", "self_attn.k_proj"):
                    n = heads if "q_proj" in part else groups
                    t = t.reshape(n, 2, -1, *t.shape[1:]).transpose(1, 2).reshape(t.shape)
            if t.ndim == 1:  # llama.cpp wants these in f32
                w.add_tensor(new, t.to(torch.float32).numpy())
            else:
                bits = t.contiguous().view(torch.uint8).numpy()
                w.add_tensor(new, np.ascontiguousarray(bits), raw_dtype=Q.BF16)
            count += 1
    w.write_header_to_file()
    w.write_kv_data_to_file()
    w.write_tensors_to_file()
    w.close()
    print(f"{path}: {count} tensors, {path.stat().st_size / 1e6:.0f} MB")


if __name__ == "__main__":
    for name in sys.argv[1:]:
        main(name)
