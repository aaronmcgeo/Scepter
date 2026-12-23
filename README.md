<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/scepter-lockup-horizontal-dark.svg">
    <img alt="Scepter" src="assets/brand/scepter-lockup-horizontal.svg" width="420">
  </picture>
</p>

<p align="center">A compiled language with Python syntax, built to run AI fast on small machines.</p>

<p align="center">
  <a href="https://github.com/aaronmcgeo/Scepter/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/aaronmcgeo/Scepter/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="License: Apache 2.0" src="https://img.shields.io/badge/license-Apache%202.0-9B111E"></a>
  <a href="https://github.com/aaronmcgeo/Scepter/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/aaronmcgeo/Scepter?color=9B111E"></a>
</p>

**Status: v0.4.0** ([known issues](KNOWN_ISSUES.md)). `scepter` compiles Scepter to native programs through LLVM IR (with clang and lld) or C.
The language has functions, structs, enums with `match`, lists, dicts, sets, modules, a standard library
and `par for` loops with data races rejected at compile time. It has **tensors** whose shapes are checked at
compile time, **`grad`** in the compiler, and **Orb**, a library for neural networks. New in v0.4: a small GPT
trains faster than with PyTorch on a laptop's CPU ([bench/history.md](bench/history.md)), **GPUs** through Vulkan
([docs/gpu.md](docs/gpu.md)), a formatter, and a language server with an
[**extension for VS Code**](https://marketplace.visualstudio.com/items?itemName=aaronmcgeo.scepter-lang)
([docs/editors.md](docs/editors.md)).

```python
def loss(net: Net, x: Tensor[f32, B, 784], y: Tensor[i64, B]) -> Tensor[f32]:
    return orb.cross_entropy(net.forward(x), y)


r = value_and_grad(loss)(net, x, y)
orb.update(net, r.grad, opt)
```

## Quick start

```sh
# needs Rust (stable) and a C compiler: clang, gcc or `zig cc`
cargo install --path compiler/scepter-driver
scepter run "examples/01_hello.scep"
scepter run "examples/19_particles.scep" --release
```

`scepter check` type-checks only; `scepter build -o prog` writes an executable; `scepter emit-llvm`
and `scepter emit-c` show the generated code. `scepter fmt` formats `.scep` files. `scepter --help` lists every option. Start with the 20 programs in `examples/` and the
language reference in [docs/syntax-spec-v0.md](docs/syntax-spec-v0.md).

Speed: across nine benchmarks Scepter takes 1.1x the time of hand-written C (geometric mean; from
0.4x where the memory manager helps to 1.7x for a string-heavy program); see
[bench/RESULTS.md](bench/RESULTS.md). Memory: [docs/memory-model.md](docs/memory-model.md).
Tensors: [docs/tensors.md](docs/tensors.md), gradients: [docs/grad.md](docs/grad.md), Orb:
[docs/orb/api.md](docs/orb/api.md), compared with PyTorch: [bench/RESULTS-phase4_5.md](bench/RESULTS-phase4_5.md).
How the compiler works: [docs/compiler-architecture.md](docs/compiler-architecture.md). The language
server for editors, `scepter lsp`: [docs/lsp.md](docs/lsp.md). VS Code, Neovim and Helix:
[docs/editors.md](docs/editors.md).

## What Scepter aims for

- **Python syntax, static types, compiled ahead of time** to native code.
- **"Atom Economy" memory:** garbage collected from your view, near-zero cost underneath
  (inferred lifetimes, stack allocation, reuse in place, reference counting, per-step arenas).
- **Orb, a built-in AI library** aiming for PyTorch parity ([where it stands](docs/orb/parity.md)),
  loading GGUF and safetensors, with 4-bit and 8-bit quantization.
- **Train small, run big:** built for laptops with 8 GB of RAM and integrated GPUs (Vulkan first).
- **Linux, Windows and macOS/BSD**, on x86-64 and ARM64.

These are goals. Today Scepter has the language core, a native compiler, Atom Economy memory, tensors,
gradients, the first version of Orb, and a back end for GPUs that is still slower than the CPU on laptops.
GGUF and quantization come in later phases.

## Roadmap

Nine phases, from learning (Phase 0) to a self-hosting v1.0 and beyond. See [ROADMAP.md](ROADMAP.md).
Design decisions are logged in [docs/decisions.md](docs/decisions.md).

## Layout

```
compiler/    the Rust compiler (syntax, sema, ir, vizier, codegen-c, codegen-llvm, lsp, driver); binary `scepter`
editors/     the extension for VS Code
runtime/     the C runtime every compiled program uses (allocator, cycle collector, thread pool, tensors, GPUs)
stdlib/      the standard library and Orb, written in Scepter (`std.*`, `orb.*`)
prototype/   the Python prototype interpreter (the reference for behaviour)
examples/    20 example programs; tests/ has conformance, modules, memory, stdlib and par programs
             and a 352-program corpus from the prototype's tests
bench/       benchmarks against hand-written C and PyTorch, and their history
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
