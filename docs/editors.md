# Editors

Scepter has a language server ([lsp.md](lsp.md)), so every editor that speaks the Language Server Protocol can
show errors, types, completion and the rest. For VS Code there is an extension that also brings colours,
snippets and commands.

## Install the compiler and the server

[install.md](install.md): one line, without Rust and without an administrator. Both programs, `scepter` and `scepter-lsp`, come with it.
Try `scepter --version` and `scepter-lsp --version`. `scepter lsp` starts the same server.

## VS Code

The extension is on the [Marketplace](https://marketplace.visualstudio.com/items?itemName=aaronmcgeo.scepter-lang):

```sh
code --install-extension aaronmcgeo.scepter-lang
```

It is there for Windows x64, with the language server in it: errors, hover and completion work without anything else.
Running programs needs the compiler. When there is none, the extension offers to install it; *Scepter: Install or Update the Compiler* does it at any time. It says so when the compiler and
the extension do not have the same version, and once a day when there is a new release (`scepter.checkForUpdates`). Other systems have no package on the Marketplace yet.

To build it yourself, on any system (source: [editors/vscode](../editors/vscode)):

```sh
python tasks.py vsix
code --install-extension editors/vscode/scepter-lang-win32-x64-0.6.1.vsix   # the name contains your system
```

This needs Rust and Node.js 22 or newer. The package contains the language server for the system it was made
on. The workflow *Extension packages* on GitHub makes and tests the packages for Windows x64, Linux (x64, arm64)
and macOS (Intel, Apple silicon); they are attached to its runs.

In this repository the extension prefers the server in `target/release` or `target/debug`.

Settings, commands and tasks: [editors/vscode/README.md](../editors/vscode/README.md).

### The icon in the Windows Explorer

The [installer](install.md) gives `.scep` files their icon. If you have only the extension, its command *Scepter: Register .scep File Icon in Windows* gives them their icon in the Explorer and opens them with
VS Code. It asks first, changes only your own user account and needs no administrator. If Windows asks which program to
use the next time you open a file, choose VS Code.

It writes two keys and copies the icon to the storage folder of the extension. To undo it, in PowerShell (this also takes away *Run with Scepter* from the installer):

```powershell
Remove-Item -Recurse "HKCU:\Software\Classes\.scep", "HKCU:\Software\Classes\Scepter.SourceFile"
```

To do it by hand: right-click a `.scep` file, *Open with*, *Choose another app*, VS Code, *Always*. That sets the program, but
not the icon.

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
vim.filetype.add({ extension = { scep = "scepter" } })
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
file-types = ["scep"]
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
- Files end in `.scep`; the language is called `scepter`.
- Settings are optional: [lsp.md](lsp.md), "Settings".

## Planned

A Tree-sitter grammar would bring colours to Neovim and Helix and make a Zed extension possible. Scepter's
blocks are made of indentation, so it needs an external scanner, like the grammar for Python.
