# Changelog

## 0.4.1

- Packages for Linux (x64, arm64) and macOS (Intel, Apple silicon), each with its own language server.

## 0.4.0

The first version, together with Scepter 0.4.0.

- Colours, brackets, indentation, folding and snippets for `.sct` files.
- The language server: errors while typing, hover with tensor shapes, completion, signature help, go to
  definition, references, rename, quick fixes, inlay hints, colours by meaning, outline, formatting.
- On Windows x64 the language server is included.
- Commands and buttons to run, check and build a file, and to show the generated C, the LLVM IR and the
  report of the optimizer.
- Tasks of the type `scepter`, and the problem matcher `$scepter`.
- The version and the back end in the status bar.
- `scepter.device`: `cpu` keeps programs that ask for the GPU on the CPU.
- A walkthrough: "Get started with Scepter".
