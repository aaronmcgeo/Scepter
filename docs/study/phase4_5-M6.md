# Study note P45-M6: how an editor understands Scepter

Code: [compiler/scepter-lsp](../../compiler/scepter-lsp/src). Reference: [docs/lsp.md](../lsp.md).

## The idea: one brain, many editors

VS Code does not know Scepter, and it should not have to. It starts a program, the **language server**, and
the two send each other messages (JSON, with the length in front) over stdin and stdout:

```text
editor -> server   "the text of a.scep is now ..."
server -> editor   "line 3, column 10: cannot find `y`"
editor -> server   "what is at line 1, column 4?"
server -> editor   "(variable) x: Tensor[f32, B, 10]"
```

Neovim, Helix and Zed speak the same protocol, so one server serves them all.

## Step by step: what happens when you hover

1. The editor sends a line and a column. `text.rs` turns them into a character offset.
2. `Workspace::analysis` returns the last run of the front end, if no file it read has changed.
3. `Index::at` finds the name at that offset, and its **symbol**.
4. The symbol leads to the definition, and the checker's table to the type *at this place*: `x` can be
   `Tensor[f32, 3, 4]` on one line and something else later.
5. The lines above the definition that start with `##` are its documentation.

## Key ideas

- **A symbol is an identity, not a text.** Two loops can both use `x`. A local variable's symbol is the
  place where it is declared, so the two never mix. Rename (M7) depends on exactly this.
- **Tolerance has levels.** A broken line should cost that line, not the file. Each stage got a version
  that skips what it cannot read and keeps the positions of the rest.
- **Two ways through the front end, on purpose.** Diagnostics must be exactly the compiler's. Hover may
  guess. Mixing the two would make the editor invent errors, or hide them.
- **Cache by what was read.** Knowing *which files* an answer depends on is enough to know when it is old.

## What the tests found

- **A definition right after another block had an outline of one line.** The token that closes the block
  above starts at the same place as the next `def`, and the search began with that token.
- **One message that made no sense ended the server.** The fuzz test did not find it, because it only sent
  well-formed messages. A fuzz test covers what it varies, and nothing else.
- To see that the fuzz test can fail at all, a panic was planted in one request. It was found in case 49.

## Three things to try

1. Run `python tasks.py lsp-test`, then add a line with `##` above a function in `examples/`, open it with
   the test editor (`Editor::hover` in `tests/common/mod.rs`) and read what comes back.
2. In `index.rs`, remove the `push` and `pop` of the scope around a `for` loop. Which test fails, and why
   that one?
3. Hover over an operator shows the type of the expression. Make it show the types of both sides as well.
