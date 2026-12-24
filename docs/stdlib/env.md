# std.env

| Function | |
| --- | --- |
| `args() -> list[str]` | the arguments after the program name: `scepter run prog.scep -- a b` gives `["a", "b"]` (also with `python -m scepter_proto run prog.scep -- a b`) |
| `get(name) -> Option[str]` | an environment variable |
| `exit(code)` | end the program now; 0 means that it went well |

Arguments and variables are read as UTF-8 on every platform (on Windows through the UTF-16 APIs).
