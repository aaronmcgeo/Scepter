# Scepter

A compiled language with Python syntax, built to run AI fast on small machines.

**Status:** Phase 0: learning and setup. No compiler yet.

## What Scepter aims for

- **Python syntax, static types, compiled ahead of time** to native code.
- **"Atom Economy" memory:** garbage collected from your view, near-zero cost underneath
  (inferred lifetimes, stack allocation, reuse in place, reference counting, per-step arenas).
- **Orb, a built-in AI library** aiming for PyTorch parity, loading GGUF and safetensors,
  with 4-bit and 8-bit quantization.
- **Train small, run big:** built for laptops with 8 GB of RAM and integrated GPUs (Vulkan first).
- **Linux, Windows and macOS/BSD**, on x86-64 and ARM64.

These are goals, not features. None of them exist yet.

## Roadmap

Nine phases, from learning (Phase 0) to a self-hosting v1.0 and beyond. See [ROADMAP.md](ROADMAP.md).
Design decisions are logged in [docs/decisions.md](docs/decisions.md).

## Layout

```
learning/    Phase 0 exercises: indent lexer, calculators (Python, Rust), Lox, micrograd
tools/       test runners
docs/        decision log, learning log
devlog/      development posts
tasks.py     task runner: python tasks.py help
```

## About

Built in public, solo, by Aaron.

## License

Apache License 2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
