# Scepter prototype (Phase 1)

A Python implementation of Scepter's front end: lexer, parser, type checker and a tree-walking
interpreter. **It is throwaway by design.** Its job is to find out what Scepter should look like.
What lasts is `docs/syntax-spec-v0.md`, `docs/decisions.md` and `examples/`. Phase 2 rebuilds all
of this in Rust.

Speed doesn't matter here; clarity does.

## Run it

From the repo root (quote paths: this one has a space):

```powershell
python tasks.py scep "examples/01_hello.scep"                  # run one file
python -m scepter_proto tokens|ast|check|run "<file.scep>"      # needs PYTHONPATH=prototype
python tasks.py proto-test                                    # unit tests
python tasks.py examples                                      # golden tests for examples/
```

`python tasks.py scep` sets `PYTHONPATH` for you. Exit codes: `0` ok, `65` compile error
(lex, parse or type), `70` runtime error, `1` a stage isn't written yet, `2` bad usage.

## Who writes what

| File | Written by |
| --- | --- |
| `lexer.py`, `parser.py`, `checker.py`, `interpreter.py` | **Aaron** (skeletons with `TODO(human)`) |
| `tokens.py`, `ast.py`, `types.py` | skeletons; Aaron adds kinds, nodes and types as decided |
| `source.py`, `diagnostics.py`, `debug.py`, `__main__.py` | tooling (Claude) |

Stages report errors by raising `CompileError([...])` (lex, parse, check) or
`RuntimeFailure(diagnostic)` (interpreter). See `diagnostics.py`.
