# Roadmap

> Condensed version. The full design doc will be exported here later.

| Phase | Name | Rough dates | Goal | Gate |
| --- | --- | --- | --- | --- |
| 0 | Learn and set up | 21 Dec 2026 to 4 Jan 2027 | Foundations and a public repo | All exercises pass; exit checklist ticked |
| 1 | Python prototype | 21 Dec 2026 | Test the syntax | 20 sample programs run; syntax spec v0 |
| 2 | Stage 0 compiler in Rust (v0.1) | 21 Dec 2026 | Native programs via a C backend | `fib(35)` and matmul within 10% of C |
| 3 | Memory, stdlib, LLVM (v0.2) | 22 Dec 2026 | Atom Economy memory model | No leaks; within 10% of C |
| 4 | Tensors, grad, Orb (v0.3) | 22 Dec 2026 | The AI core on the CPU | Compile-time shape errors; beats PyTorch on CPU |
| 4.5 | Speed, GPU, editor (v0.4) | 24 Dec 2026 | Fused CPU kernels, a Vulkan back end, a language server, a VS Code extension | Faster than PyTorch on the CPU; the same results on the laptop's own GPU |
| 5 | Run real LLMs (v0.5) | 24 to 27 Dec 2026 | 1B 4-bit LLM on the i3 laptop | Faster than PyTorch on CPU, published |
| 6 | Python interop (v0.6) | 27 to 30 Dec 2026 | Import any Python package | NumPy and pandas work; overhead published |
| 7 | Self-hosting and all platforms (v1.0) | Nov 2028 to mid 2029 | Compiler written in Scepter | Full test suite on every platform |
| 8 | Hosting platform | After v1.0 | Registry, playground, docs | Then: the agentic OS |

Dates in 2026 are when a phase was finished; the others are estimates at 10 to 15 hours a week; exam weeks are light weeks.
