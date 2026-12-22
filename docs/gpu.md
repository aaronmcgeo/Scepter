# GPU

**Planned for Phase 4.5 (v0.4.0).** Scepter v0.3.0 computes on the CPU only.

What exists today: `orb.device("cpu" | "gpu" | "auto")` and `x.to(device)` are part of the language, so
programs can already be written for both. Without a GPU back end, `"gpu"` prints a warning once per call and
uses the CPU, and `"auto"` is the CPU.

The plan: Vulkan, because it runs on GPUs of every vendor and needs only the graphics driver; compute shaders
written by Vizier from the same kernels as the CPU loops; and on chips where CPU and GPU share memory, tensors
that both use without copying.
