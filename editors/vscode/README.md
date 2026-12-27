# Scepter for VS Code

[Scepter](https://github.com/aaronmcgeo/Scepter) is a compiled, statically typed language with Python syntax,
built to run AI fast on small machines. This extension makes VS Code understand it.

## What you need

| For | You need |
| --- | --- |
| Colours, snippets, folding | nothing else |
| Errors while you type, hover, completion, go to definition, rename, formatting | nothing else on Windows (x64), Linux (x64, arm64) and macOS (Intel, Apple silicon): the language server is included. On other systems, install it yourself |
| Running, checking and building programs, and looking at the generated code | the Scepter compiler, `scepter`. It brings everything else that it needs |

None of the editor features need the compiler. It is not part of this package:
the extension offers to download it when there is none ([what it does](https://github.com/aaronmcgeo/Scepter/blob/main/docs/install.md)).

## What you get

- **Errors while you type**, with the same words as the compiler. The language server is built from the
  compiler's own parser and type checker.
- **Tensor shapes.** Hover over a tensor, or see the shape in the text where it is stored:
  `y: Tensor[f32, B, 10] = x @ w`. A product of shapes that do not fit is an error before anything runs.
- **Completion** of names, fields, methods, modules and the cases of a `match`, also in a line that is not
  finished.
- **Rename** in every file. A rename that would change what the program means is refused.
- **Quick fixes:** misspelled names, missing imports, missing cases, conversions.
- **Go to definition** (into the standard library too), find references, signature help, outline, folding.
- **Formatting** with `scepter fmt`.
- **Run, check and build** with the buttons above the editor. Errors land in the Problems panel.
- **Look inside:** the generated C or LLVM IR, and what the optimizer did.

## Commands

| Command | |
| --- | --- |
| Scepter: Run File, Check File, Build | also above the editor |
| Scepter: Emit C, Emit LLVM IR, Show Vizier Report | opens beside the file |
| Scepter: Format Document | |
| Scepter: Select Back End | C or LLVM; also a click on the status bar |
| Scepter: Restart Language Server, Show Version, Open an Example | |
| Scepter: Register .scep File Icon in Windows | the icon in the Explorer, for your user account |

## Settings

| Setting | Default | |
| --- | --- | --- |
| `scepter.serverPath` | empty | the language server. Empty: a build in the open folder, then the included one, then the installed one, then the `PATH` |
| `scepter.compilerPath` | empty | the compiler. Empty: a build in the open folder, then the installed one, then the `PATH` |
| `scepter.backend` | `auto` | `auto`, `llvm` or `c` |
| `scepter.device` | `auto` | `cpu`: programs that ask for the GPU run on the CPU |
| `scepter.inlayHints.types` | on | types of new variables |
| `scepter.inlayHints.shapes` | on | shapes of tensors that are stored or returned |
| `scepter.trace.server` | `off` | writes the messages to the server to the output channel |

## Tasks

```json
{
    "type": "scepter",
    "command": "run",
    "file": "main.scep",
    "release": true,
    "args": ["--steps", "100"]
}
```

For tasks of another type, the problem matcher `$scepter` reads the compiler's messages.

## Folders you do not trust

In [Restricted Mode](https://code.visualstudio.com/docs/editor/workspace-trust) the extension runs nothing
that comes with the folder: no server or compiler from it, no paths from its settings, and not your program.

## Problems?

*Scepter: Show Version* says which programs are used. The output channel *Scepter* has the server's messages.
Please report bugs [on GitHub](https://github.com/aaronmcgeo/Scepter/issues).
