# Scepter

A compiled language with Python syntax, built to run AI fast on small machines.

**Status: v0.1.0, the Stage 0 compiler.** `scepter` compiles Scepter v0 to C and then to a native
program. The language has functions, structs, enums with `match`, lists, `Option` and `Result`, and
the syntax for tensors (checked, not executed yet). The AI parts below are still goals.

## Quick start

```sh
# needs Rust (stable) and a C compiler: clang, gcc or `zig cc`
cargo install --path compiler/scepter-driver
scepter run "examples/01_hello.sct"
scepter run "examples/19_particles.sct" --release
```

`scepter check` type-checks only; `scepter build -o prog` writes an executable; `scepter emit-c` shows
the generated C. `scepter --help` lists every option. Start with the 20 programs in `examples/` and the
language reference in [docs/syntax-spec-v0.md](docs/syntax-spec-v0.md).

Speed: `fib(35)` runs within 5% of hand-written C; see [bench/RESULTS.md](bench/RESULTS.md).
How the compiler works: [docs/compiler-architecture.md](docs/compiler-architecture.md).

## What Scepter aims for

- **Python syntax, static types, compiled ahead of time** to native code.
- **"Atom Economy" memory:** garbage collected from your view, near-zero cost underneath
  (inferred lifetimes, stack allocation, reuse in place, reference counting, per-step arenas).
- **Orb, a built-in AI library** aiming for PyTorch parity, loading GGUF and safetensors,
  with 4-bit and 8-bit quantization.
- **Train small, run big:** built for laptops with 8 GB of RAM and integrated GPUs (Vulkan first).
- **Linux, Windows and macOS/BSD**, on x86-64 and ARM64.

These are goals. Today Scepter has the language core and a native compiler; Atom Economy, Orb,
GPUs and quantization come in later phases.

## Roadmap

Nine phases, from learning (Phase 0) to a self-hosting v1.0 and beyond. See [ROADMAP.md](ROADMAP.md).
Design decisions are logged in [docs/decisions.md](docs/decisions.md).

## Layout

```
compiler/    the Rust compiler (syntax, sema, ir, codegen-c, driver); binary `scepter`
runtime/     the small C runtime every compiled program uses
prototype/   the Python prototype interpreter (the reference for behaviour)
examples/    20 example programs; tests/ has 75 conformance programs and a 348-program corpus
bench/       benchmarks against hand-written C
learning/    Phase 0 exercises: indent lexer, calculators (Python, Rust), Lox, micrograd
tools/       test runners and differential testers
docs/        decision log, learning log
devlog/      development posts
tasks.py     task runner: python tasks.py help
```

## About

Built in public, solo, by Aaron.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
