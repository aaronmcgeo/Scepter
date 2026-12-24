# std.fs

Text files are UTF-8. Every operation that can fail returns a `Result` whose error is
`"<path>: <the system's message>"`.

| Function | |
| --- | --- |
| `read_text(path) -> Result[str, str]` | the whole file |
| `read_lines(path) -> Result[list[str], str]` | lines without endings; a final empty line is not counted |
| `write_text(path, text) -> Result[i64, str]` | replace the contents; Ok(characters written) |
| `append_text(path, text) -> Result[i64, str]` | add at the end (creates the file) |
| `exists(path) -> bool` | is there a regular file? |
| `folder(path) -> str` | the folder of a file, with the slash at its end: `folder("a/b.txt")` is `a/` |
| `remove(path) -> Result[bool, str]` | delete a file |

```python
import std.fs


def main():
    match std.fs.read_text("notes.txt"):
        case Ok(text):
            print(len(text))
        case Err(e):
            print(e)  # notes.txt: No such file or directory
```
