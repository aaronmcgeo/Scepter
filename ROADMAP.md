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
| 6.5 | Fast compiles, debugger, packages (v0.7) | from 31 Dec 2026 | From saving a file to the running program in about 0.1 s; a debugger; `json`, `regex` and more in the standard library; packages and C libraries | A public scoreboard against Rust |
| 6.8 | Orb 2 (v0.8) | after that | Smaller and faster models: distillation, pruning, sparse training, very few bits | Measured against the best other tool in each row |
| 7 | Big hardware (v0.9) | | CUDA, ROCm, Metal, servers with many cores | The same programs, without changes |
| 8 | General purpose (v0.10) | | Servers, WebAssembly, units and ranges in types | |
| 9 | Independence (v1.0) | | The compiler written in Scepter, without foreign tools | v1.0 comes when the scoreboard shows a win or a tie in every row, against the newest version of the best rival |

Dates in 2026 are when a phase was finished, or when the current one began. Later phases have no dates: this is one person, at 10 to 15 hours a week, with exams.
A platform for hosting and an operating system for agents come after v1.0, as projects of their own.
