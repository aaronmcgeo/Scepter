# std.io

| Function | |
| --- | --- |
| `read_line() -> Option[str]` | the next line of standard input without its line ending (`\n` or `\r\n`), or `Nothing` at the end |
| `read_lines() -> list[str]` | all remaining lines |
| `write(text)` | `text` on standard output without a newline, visible at once |
| `eprint(text)` | `text` and a newline on standard error |

`print` (built in) writes to standard output, which is buffered; `read_line` and `eprint` flush it
first, so a prompt shows before the program waits.

```python
import std.io


def main():
    match std.io.read_line():
        case Some(name):
            print("hello, " + name)
        case _:
            std.io.eprint("no input")
```
