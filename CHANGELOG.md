# Changelog

All notable changes to Scepter. Versions follow [Semantic Versioning](https://semver.org).

## [0.1.0] - 2026-12-21

The Stage 0 compiler: Scepter v0 programs compile to native executables through C.

### Added

- `scepter`, a compiler written in Rust (`compiler/`): `run`, `build`, `check`, `emit-c`, with
  `--release`, `--unchecked`, `--cc`, `-o`, `--keep-c`, `--debug-lines`, `--verbose`, and the debug
  dumps `--dump-tokens`, `--dump-ast`, `--dump-types`, `--dump-sir`.
- Front end (lexer, Pratt parser, AST, diagnostics) whose output is byte-for-byte the Python
  prototype's; type checker with the same diagnostics and suggestions.
- SIR, a typed basic-block intermediate representation, with a validator and simple passes.
- C11 back end and a small C runtime (`runtime/`): checked arithmetic, Python-compatible float
  printing and `//`/`%`, lists, strings, structs, enums, `Option`, `Result`, recursive enums, an arena.
- Debug and release build modes (see docs/decisions.md for the safety policy), a content-hash build
  cache, C compiler detection (clang, gcc, zig cc).
- 75 conformance programs (`tests/conformance/`), a 348-program corpus from the prototype's tests,
  and differential testers that compare the compiler with the prototype (`tools/`).
- Benchmarks against hand-written C (`bench/`, results in `bench/RESULTS.md`).
- Docs: docs/compiler-architecture.md, docs/phase2-report.md, docs/study/phase2-M1..M7.md.

### Changed (language, in the spec, the prototype and the compiler together)

- At most 20 syntax errors per file; nesting deeper than 100 levels is E0210.
- Calling a constant (`N(3)`) is E0409 (it used to pass the checker).
- `~x` on an unsigned type stays inside the type's width (`~5u8` is 250).
