"""Entry point: `python -m pylox [script]`.

Follows the book's Lox.main (chapter 4):
- no argument: start the REPL (read a line, run it, repeat)
- one argument: run that file
- more: print "Usage: pylox [script]" and exit with code 64

Exit codes when running a file: 65 for a syntax or resolver error, 70 for a runtime error.
Errors go to stderr; `print` output goes to stdout.
"""


def main() -> None:
    raise NotImplementedError("TODO(human)")


if __name__ == "__main__":
    main()
