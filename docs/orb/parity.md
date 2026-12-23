# Orb and PyTorch: what exists

Everything marked **done** is compared with PyTorch by `python tasks.py orb-test`, results and gradients.

| PyTorch API | Orb | Phase | Notes |
| --- | --- | --- | --- |
| `+ - * / **`, comparisons, `where`, `maximum`, `minimum` | done | 4 | |
| `exp log sqrt rsqrt sin cos tanh erf abs floor neg` | done | 4 | |
| `sum mean amax amin argmax` | done | 4 | one dimension or all |
| `matmul` | done | 4 | with vectors and batches |
| `reshape permute transpose expand squeeze unsqueeze flatten narrow select cat stack` | done | 4 | |
| `gather scatter_add embedding` | done | 4 | |
| `relu gelu silu sigmoid softmax log_softmax` | done | 4 | |
| `cross_entropy mse_loss` | done | 4 | no class weights or label smoothing |
| `nn.Linear nn.Embedding nn.LayerNorm nn.RMSNorm` | done | 4 | |
| `nn.Dropout` | partial | 4 | checked by its statistics |
| `scaled_dot_product_attention` | partial | 4 | causal or none; no other masks; fused on the CPU from 4 heads on |
| `optim.SGD optim.AdamW clip_grad_norm_` | done | 4 | no Nesterov, no AMSGrad |
| `lr_scheduler.CosineAnnealingLR` | partial | 4 | `cosine_lr`, with warmup |
| safetensors | done | 4 | reads F32, F64, I32, I64, BF16 and U8 |
| GPU tensors | planned | 4 | Vulkan; `.to(device)` exists, only the CPU works today |
| `nn.Conv1d nn.Conv2d`, pooling, `nn.BatchNorm2d` | planned | later | |
| `cumsum sort topk einsum` | planned | later | |
| `std var prod norm` | planned | later | easy to write with the above |
| quantized and 16-bit types | planned | 5 | |
| `DataLoader` with workers | planned | later | |
