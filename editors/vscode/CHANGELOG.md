# Changelog

## 0.6.1

- For Scepter 0.6.1, which builds programs on Windows with the clang of LLVM and Visual Studio too. Nothing else has changed.

## 0.6.0

- **The compiler with one click:** when there is none, the extension offers to download it. It takes about a minute and needs neither
  Rust nor an administrator. *Scepter: Install or Update the Compiler* does the same at any time.
- A message when the compiler and the extension do not have the same version, with a button that corrects it, and once a day when there is a new release
  (`scepter.checkForUpdates`).
- **Help that fits** for what people write who come from Python, C or JavaScript, and the code of every error is a link to its explanation.
- Libraries of Python (`from python import numpy as np`) and `@export` have their colours, and the names of common libraries are offered.
- Programs without `main`: the variables at the top level are known in functions, in hover, renaming and completion. `with`, `@property_test` and `@generator` too.
- `.sct` files are not Scepter files any more. `scepter migrate` renames them.

## 0.5.0

- Scepter files are now called `.scep`. `.sct` is still understood until Scepter 0.6.
- New icons, for the extension and for `.scep` files.
- *Register .scep File Icon in Windows*: the icon in the Windows Explorer.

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
