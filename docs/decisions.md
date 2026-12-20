# Decision log

Newest first. Add rows with `/decision`.

| Date | Decision | Reason |
| --- | --- | --- |
| 2026-12-20 | Indentation is spaces only; a tab in indentation is a lexer error | One unambiguous width per line; mixing tabs and spaces is a classic Python bug source |
| 2026-12-20 | Orb aims for full PyTorch parity, built as primitives, then core ops, then full API, proven by differential tests against PyTorch | Users can port PyTorch code directly; every feature gets Scepter's optimizations |
| 2026-12-20 | Language first; hosting platform second; agentic OS later, as a separate project | One finished project beats three half-built ones |
| 2026-12-20 | Python syntax, statically typed, compiled ahead of time | Easy for AI developers; speed needs static types |
| 2026-12-20 | Garbage collected from the user's view, using the layered Atom Economy model | Python-easy memory with near-zero runtime cost |
| 2026-12-20 | Python prototype first, then Stage 0 compiler in Rust; both replaced at self-hosting | Test syntax cheaply; Rust has the best compiler tooling |
| 2026-12-20 | Targets: Linux, Windows, macOS/BSD; x86-64 and ARM64 | Servers run Linux and increasingly ARM; users run Windows |
| 2026-12-20 | First GPU backend is Vulkan | Dev laptop has Intel integrated graphics; Vulkan runs on all vendors |
| 2026-12-20 | AI goal: train small, run big; load GGUF and safetensors | Fits 8 GB RAM; thousands of existing models usable at once |
| 2026-12-20 | Import Python libraries directly; rewrite the most used ones natively over time | Users keep their tools; speed where it matters |
| 2026-12-20 | Apache 2.0, solo project in Aaron's name, public from day one | Trusted by companies, patent protection; the devlog builds attention |
| 2026-12-20 | Name: Scepter; AI library working name Orb | Chosen by Aaron; library name still open |
| 2026-12-20 | Develop natively on Windows (project on D: drive, driven through T3 Code); WSL only for Linux-only tools; CI on Linux and Windows from day one | Matches Aaron's setup; CI proves Linux support continuously |
