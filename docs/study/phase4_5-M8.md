# Study note P45-M8: the VS Code extension

Code: [editors/vscode](../../editors/vscode). For users: its README. Other editors: [docs/editors.md](../editors.md).

## The idea: a thin shell

The extension understands nothing about Scepter. It has two halves:

- **Files that VS Code reads by itself** (`package.json` and what it points to): the grammar for the colours,
  brackets, snippets, buttons, settings, the problem matcher. No code runs for these.
- **About 500 lines of TypeScript**: start the language server, run the compiler, show the results.

## Step by step: what happens when you open a `.scep` file

1. `package.json` says that `.scep` belongs to the language `scepter`. That wakes up the extension.
2. `find` in `tools.ts` looks for `scepter-lsp`: the setting, a build in the open folder, the `PATH`.
3. `LanguageClient` starts it and translates: every edit becomes a message, every answer becomes an underline,
   a popup or a list.
4. The grammar has coloured the text long before that. When the server's colours arrive (*semantic tokens*),
   they are painted over it: now a parameter looks different from a variable.

## Key ideas

- **Two kinds of colours.** The grammar is a set of regular expressions: fast, and wrong now and then. The
  server knows what a name means, but it needs a moment.
- **A problem matcher** is a pair of regular expressions that reads the compiler's messages in the terminal.
  `applyTo: closedDocuments` keeps it quiet about open files, where the server already shows the same error.
- **Opening a folder must be harmless.** The folder can contain a program called `scepter-lsp`, or a setting
  that points to one. Until you say that you trust it, the extension uses neither.
- **Windows locks a program while it runs.** A server started from `target/debug` would make the next
  `cargo build` fail. So the extension runs a copy.

## What the tests found

- With VS Code 1.100 the errors of a task never reached the Problems panel. Nothing in the documentation says
  so. The package now asks for 1.105, where it works.
- The program that tests the grammar crashed after it had passed, in 5 of 14 runs. Running it again would have
  hidden that. It ended itself while Node was still closing something; now it is allowed to finish.
- A test was called "runs, checks and builds" and did not build. Names of tests are claims too.

## Three things to try

1. `python tasks.py vsix`, then `code --install-extension editors/vscode/scepter-lang-win32-x64-0.4.0.vsix`. Open this
   repository and hover over things in `examples/ai/tiny_gpt.scep`.
2. Add a snippet for `value_and_grad` to `snippets/scepter.json` and package it again.
3. In the grammar, give `par for` a scope of its own (`keyword.control.parallel`) for both words, and adapt
   `test/grammar/language.scep`. `npm run test:grammar` tells you whether you got it right.
