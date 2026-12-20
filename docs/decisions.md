# Decision log

Newest first. Add rows with `/decision`.

| Date | Decision | Reason |
| --- | --- | --- |
| 2026-12-21 | Keywords in v0: def return if elif else while for in break continue pass and or not match case struct enum model par comptime True False None. Reserved for later (using one as a name is an error): import from as impl trait const mut var let class try except raise with yield async await global lambda del is assert fn type unsafe (DQ-06) | autonomous default |
| 2026-12-21 | Autonomous mode on (Aaron's instruction): Claude wrote reference solutions for the indent lexer, both calculators and micrograd, each with a STUDY.md; the golden rule is suspended in `learning/**` until Aaron says "back to normal mode"; pylox stays a skeleton | Aaron's instruction; he studies from the solutions and STUDY.md |
| 2026-12-21 | Rust stays on the GNU toolchain; the MSVC linker still fails (`link.exe` needs the C++ build tools workload, an admin install) | default, autonomous mode |
| 2026-12-21 | Line continuation: implicit inside `( )`, `[ ]`, `{ }` only; no backslash continuation (DQ-05) | default, autonomous mode (the option recommended to Aaron: one hard-to-misuse rule) |
| 2026-12-21 | Strings: double quotes only; escapes `\n \t \\ \" \0`; raw strings `r"..."`; no f-strings or interpolation in v0 (later) (DQ-04; Aaron took the recommendation) | One quote style and a small lexer; interpolation is the largest lexer feature and doesn't change the core design |
| 2026-12-21 | Number literals: `_` separators, hex `0x`, binary `0b`, octal `0o`, decimals and exponents (`1e-3`); integers default to `i64`, floats to `f64`; type suffixes on literals (`10u8`, `1.0f32`) (DQ-03; Aaron took the recommendation) | Explicit literal types keep the checker simple and suit small `f32`/`u8`/`i8` AI code; defaults may be revisited in DQ-14 |
| 2026-12-21 | Comments: `#` line comments only; no doc comments or docstrings in v0 (doc comments deferred to Phase 2 or later) (DQ-02) | Smallest lexer rule; nothing to carry in the AST; `##` is already a valid comment, so adding doc comments later breaks nothing |
| 2026-12-20 | Indent width: any consistent width (Python's rule), not fixed at 4; each dedent must land on a width an open block used (DQ-01) | Matches the Phase 0 indent lexer; stricter rules can be added later by a formatter without breaking programs |
| 2026-12-20 | Start Phase 1 before Phase 0 is finished (Aaron typed "start Phase 1 anyway" at the Step 0 gate, and repeated it on 2026-12-21 in autonomous mode); unfinished Phase 0 items (pylox, MSVC, devlog 001) carry forward in PROGRESS.md | Aaron studies in parallel with Phase 1 |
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
