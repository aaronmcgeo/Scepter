# Editors

Scepter has a language server ([lsp.md](lsp.md)), so every editor that speaks the Language Server Protocol can
show errors, types, completion and the rest. For VS Code there is an extension that also brings colours,
snippets and commands.

## Install the compiler and the server

You need Rust (stable) and a C compiler: clang, gcc or `zig cc`.

```sh
git clone https://github.com/aaronmcgeo/Scepter
cd Scepter
cargo install --path compiler/scepter-driver   # scepter
cargo install --path compiler/scepter-lsp      # scepter-lsp
```

Both go to cargo's `bin` folder, which is on the `PATH` after a normal Rust installation. Try
`scepter --version` and `scepter-lsp --version`. `scepter lsp` starts the same server.

## VS Code

The extension is on the [Marketplace](https://marketplace.visualstudio.com/items?itemName=aaronmcgeo.scepter-lang):

```sh
code --install-extension aaronmcgeo.scepter-lang
```

It is there for Windows x64, with the language server in it: errors, hover and completion work without anything else.
Running programs needs the compiler (above). Other systems have no package on the Marketplace yet.

To build it yourself, on any system (source: [editors/vscode](../editors/vscode)):

```sh
python tasks.py vsix
code --install-extension editors/vscode/scepter-lang-win32-x64-0.4.1.vsix   # the name contains your system
```

This needs Rust and Node.js 22 or newer. The package contains the language server for the system it was made
on. The workflow *Extension packages* on GitHub makes and tests the packages for Windows x64, Linux (x64, arm64)
and macOS (Intel, Apple silicon); they are attached to its runs.

In this repository the extension prefers the server in `target/release` or `target/debug`.

Settings, commands and tasks: [editors/vscode/README.md](../editors/vscode/README.md).

Visual Studio (not VS Code) is not supported. It has a client for language servers, so it could be.

## Neovim

Neovim 0.11 or newer. Tried on 2026-12-23 with 0.13.0 on Windows, with exactly these two files: diagnostics,
hover and inlay hints work.

`~/.config/nvim/lsp/scepter.lua` (on Windows `~/AppData/Local/nvim/lsp/scepter.lua`):

```lua
return {
  cmd = { "scepter-lsp" },
  filetypes = { "scepter" },
  root_markers = { ".git" },
  init_options = { inlayHints = { types = true, shapes = true } },
}
```

`init.lua`:

```lua
vim.filetype.add({ extension = { sct = "scepter" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "scepter",
  callback = function()
    vim.bo.commentstring = "# %s"
    vim.bo.expandtab = true
    vim.bo.shiftwidth = 4
  end,
})
vim.lsp.enable("scepter")
vim.lsp.inlay_hint.enable(true)
```

The server colours the names (semantic tokens). Keywords, numbers and strings stay plain, because there is no
Tree-sitter grammar yet. (`:set syntax=python` may help; not tried.)

## Helix

Checked on 2026-12-23 with Helix 25.07.1 on Windows: `hx --health scepter` accepts this file and finds the
server. **Not tried in the running editor.**

`~/.config/helix/languages.toml` (on Windows `~/AppData/Roaming/helix/languages.toml`):

```toml
[language-server.scepter-lsp]
command = "scepter-lsp"
config = { inlayHints = { types = true, shapes = true } }

[[language]]
name = "scepter"
scope = "source.scepter"
file-types = ["sct"]
roots = [".git"]
comment-token = "#"
indent = { tab-width = 4, unit = "    " }
language-servers = ["scepter-lsp"]
```

`hx --health scepter` says whether the server is found. There are no colours without a Tree-sitter grammar.

## Zed

Zed starts language servers through extensions, and there is none for Scepter yet: it needs a Tree-sitter
grammar first. **Not supported at the moment.**

## Another editor

- Start `scepter-lsp` (no arguments) and talk to it over stdin and stdout.
- Files end in `.sct`; the language is called `scepter`.
- Settings are optional: [lsp.md](lsp.md), "Settings".

## Planned

A Tree-sitter grammar would bring colours to Neovim and Helix and make a Zed extension possible. Scepter's
blocks are made of indentation, so it needs an external scanner, like the grammar for Python.
