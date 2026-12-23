# The language server

`scepter-lsp` (also `scepter lsp`) speaks the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
over stdin and stdout. An editor starts it, sends it every edit, and asks it questions. It uses the
compiler's own lexer, parser, checker and formatter, so an editor never disagrees with `scepter check`.

## What it can do

| Feature | Request | Notes |
| --- | --- | --- |
| Diagnostics while typing | `publishDiagnostics` | sent 200 ms after the last edit; same codes, places and texts as `scepter check` |
| Hover | `hover` | types, tensor shapes, signatures, `##` comments; the type of any expression |
| Go to definition, to type definition | `definition`, `typeDefinition` | also into the standard library |
| Find references | `references` | in every `.scep` file of the workspace, open or not |
| Highlight a name | `documentHighlight` | reads and writes |
| Outline, search by name | `documentSymbol`, `workspace/symbol` | |
| Formatting | `formatting`, `rangeFormatting` | `scepter fmt`; only the lines that change |
| Completion | `completion` | names that can be used at this place, members after a dot, modules, the cases of a `match`, the fields of a struct that is being built |
| Signature help | `signatureHelp` | also by name: `Point(y=` |
| Rename | `rename`, `prepareRename` | in every file; refused when it would change the program |
| Quick fixes | `codeAction` | "did you mean", a missing import, missing cases, a missing conversion |
| Inlay hints | `inlayHint` | types of new variables; shapes of tensors when they are stored or returned |
| Colours by meaning | `semanticTokens/full` | names only; keywords and numbers are left to the editor's grammar |
| Folding | `foldingRange` | blocks, brackets, comments, imports |

**Settings.** `{"inlayHints": {"types": true, "shapes": true}}`, sent as `initializationOptions` or as
`settings.scepter` of `workspace/didChangeConfiguration`. Both are on by default.

## How it works

`compiler/scepter-lsp/src`, from the bottom up:

- **`text.rs`**: the protocol counts lines from 0 and UTF-16 units, the compiler counts characters. URIs
  become paths.
- **`analysis.rs`**: `Workspace` is where text comes from (an open document first, then the disk).
  `Analysis` is one run of the front end for one file.
- **`index.rs`**: which name means what. Every name in the file gets a *symbol*; two names are the same
  thing exactly when their symbols are equal. Scopes work as in the checker, types come from its tables.
- **`cursor.rs`**: where the cursor is in a line that may not parse: which brackets are open, whether it is
  in a string, what stands before the dot. It looks at characters only.
- **`features.rs`, `complete.rs`, `edits.rs`, `decorate.rs`**: one function per request, from an `Analysis`
  to the answer.
- **`builtins.rs`**: what hover says about `print`, `list.sort` and the like.
- **`server.rs`**: the loop. One thread does everything in order.

### Half-written programs

The compiler stops at the first stage that finds an error. That is right for a compiler and useless in an
editor, where the line being typed is nearly always wrong. So there are two ways through the front end:

1. **Diagnostics** come from the functions that `scepter check` calls. Nothing is added or left out.
2. **Everything else** uses their tolerant forms when a file does not parse: `lex_tolerant` reads the part
   of a line it cannot understand as blank, `parse_tolerant` leaves a broken statement out, `load_tolerant`
   goes on after a missing module, and `check_tolerant` returns its tables together with the errors.

A broken header (`if x ==`) takes its block with it. Hover works in the rest of the file.

### Trial copies

Some questions are about a program that does not exist yet. `Workspace::trial` makes a copy in which some
files have another text, and analyses that:

- **Completion after a dot.** `print(p.` does not parse, so nobody knows what `p` is. First a made-up name is
  put behind the dot. If that is not enough, the whole statement is replaced by `p.` and that name. In the
  copy the checker finds the type of `p` as it always does.
- **Signature help** does the same with the function in front of the bracket.
- **Rename** applies its edits to a copy. If the compiler then reports something new, or the renamed thing
  has another number of uses than before, the new name was taken: the rename is refused and nothing
  changes. So there is no list of rules about what may be renamed to what. If a file that uses the name has
  a syntax error, some uses may be invisible, and the rename is refused as well.

Renaming a field of a `model` also changes the names under which `orb.save` stores its parameters. Files
that were saved before do not load any more after that.

### What is checked again

An `Analysis` remembers every file it read, with a hash of the text (also those it looked for and did not
find). It is used until one of them changes. So an edit checks that file again and the open files that
import it, and nothing else. Within a file everything is done again: that takes 18 ms for 1,000 lines.

### Modules

`scepter check` on a file without `main` says that `main` is missing (E0304). In an editor that would mark
every module as wrong. If another file of the workspace imports the file, it is checked as part of a
program that imports it. This is the only difference from `scepter check` on the same file.

### The standard library

It is built into the compiler, so there is no file to jump to. The server writes the files it needs to
`scepter-<version>/stdlib` in the folder for temporary files. Files in a folder called `stdlib` are checked
as library modules, which is how the ones in this repository work.

## It must not crash

- A panic while answering is caught. The editor gets an error for that request, the log says which request
  it was, and the server goes on. The same goes for a message that makes no sense.
- The checker is recursive, so the server runs on a thread with a stack of 256 MB, like the compiler.
- `tests/fuzz.rs` breaks 500 programs at random, edits them at random and asks everything in between.
  Any panic or missing answer fails the test.

## Speed

Measured on 2026-12-23 on an i3-1215U, optimized build, a generated program of 1,000 lines with tensors,
structs and calls: from an edit to its diagnostics, without the pause of 200 ms, 18 ms (median of 11, the
slowest 28 ms). The goal was 300 ms. With a debug build it is about 100 ms. In 20,000 fuzz cases (450,000
requests) the slowest answer took 67 ms. Completion after a dot on a line that does not parse, at the end of
the same 1,000 lines: 24 ms (slowest 41 ms). `python tasks.py lsp-test --long` measures all of it again.

Searching a workspace for references checks every file that contains the word, the first time.

## Tests

`python tasks.py lsp-test` (also part of `check`):

- `tests/lsp.rs` starts the real server and talks to it over stdio, one test per feature. One of them opens
  every program of the examples and the corpus and compares the diagnostics with those of the compiler.
- `tests/editing.rs`: completion, rename, fixes and the rest. Edits are applied, and the result must compile.
- `tests/properties.rs` tries every program in the repository: wherever a name is used, completion must offer
  it, and renaming something and back must give the same text. `check` takes every tenth name, `--long` all
  (9,769 places and 1,788 names).
- `tests/fuzz.rs`, as above.
- Unit tests next to the code.

## Adding a feature

1. Write a function (in `features.rs`, or where it fits) that takes an `Analysis` (and an offset) and returns the type from
   `lsp-types`.
2. Add the request to `answer` in `server.rs`, and the promise to `capabilities`.
3. Add a test to `tests/lsp.rs` and the request to the list in `tests/fuzz.rs`.
