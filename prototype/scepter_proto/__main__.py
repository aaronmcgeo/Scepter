"""Command line: python -m scepter_proto <run|check|tokens|ast> "<file.scep>"

Exit codes (same as pylox): 0 ok, 65 compile error (lex, parse or type), 70 runtime error.
A stage that is still TODO(human) prints a note and exits with 1.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import intrinsics
from .checker import check
from .debug import dump_ast, dump_tokens
from .diagnostics import CompileError, RuntimeFailure, render
from .interpreter import interpret
from .lexer import lex
from .modules import SourceMap, load_program
from .parser import parse
from .source import Source

EXIT_OK = 0
EXIT_UNIMPLEMENTED = 1
EXIT_USAGE = 2
EXIT_COMPILE_ERROR = 65
EXIT_RUNTIME_ERROR = 70

COMMANDS = {
    "run": "lex, parse, check, then interpret",
    "check": "stop after type checking; print diagnostics or 'ok'",
    "tokens": "dump the tokens",
    "ast": "dump the AST",
}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="scepter_proto", description="Scepter Phase 1 prototype.")
    parser.add_argument(
        "command", choices=list(COMMANDS), help="; ".join(f"{k}: {v}" for k, v in COMMANDS.items())
    )
    parser.add_argument("file", help="a .scep source file")
    argv = sys.argv[1:] if argv is None else argv
    # `run file -- a b c`: everything after `--` goes to the program (std.env.args()).
    if "--" in argv:
        cut = argv.index("--")
        intrinsics.PROGRAM_ARGS[:] = argv[cut + 1 :]
        argv = argv[:cut]
    args = parser.parse_args(argv)

    path = Path(args.file)
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as err:
        print(f"error: cannot read {args.file}: {err.strerror}", file=sys.stderr)
        return EXIT_USAGE
    # Forward slashes so messages look the same on Windows and Linux (the golden tests rely on it).
    source = Source(path.as_posix(), text)
    if source.name.lower().endswith(".sct"):
        print(
            "error[E0309]: Scepter files end in `.scep`, not in `.sct`\n"
            f" --> {source.name}\n"
            "  = help: `scepter migrate` renames all `.sct` files of a folder; "
            "`scepter migrate --dry-run` only says which\n",
            file=sys.stderr,
        )
        return 65
    smap = SourceMap()
    smap.add(source)  # the loader adds the imported files

    try:
        return _run(args.command, source, smap)
    except CompileError as err:
        for diagnostic in err.diagnostics:
            print(render(diagnostic, smap.for_span(diagnostic.span)), file=sys.stderr, end="\n\n")
        count = len(err.diagnostics)
        if count > 1:
            print(
                f"error: could not run `{source.name}` because of {count} errors", file=sys.stderr
            )
        return EXIT_COMPILE_ERROR
    except RuntimeFailure as err:
        print(render(err.diagnostic, smap.for_span(err.diagnostic.span)), file=sys.stderr)
        return EXIT_RUNTIME_ERROR
    except NotImplementedError:
        print("this stage is not written yet (TODO(human))", file=sys.stderr)
        return EXIT_UNIMPLEMENTED


def _run(command: str, source: Source, smap: SourceMap) -> int:
    tokens = lex(source)
    if command == "tokens":
        print(dump_tokens(tokens))
        return EXIT_OK
    if command == "ast":
        print(dump_ast(parse(tokens, source)))
        return EXIT_OK
    module, _ = load_program(source, smap)
    check(module, source)
    if command == "check":
        print("ok")
        return EXIT_OK
    interpret(module)
    return EXIT_OK


if __name__ == "__main__":
    sys.exit(main())
