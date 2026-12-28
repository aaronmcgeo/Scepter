# std.env

| Function | |
| --- | --- |
| `args() -> list[str]` | the arguments after the program name: `scepter run prog.scep -- a b` gives `["a", "b"]` (also with `python -m scepter_proto run prog.scep -- a b`) |
| `get(name) -> Option[str]` | an environment variable |
| `set_threads(n)` | how many threads `par for` and tensors use from now on. Counts more than `SCEPTER_THREADS`; 0 goes back to it |
| `cores() -> i64` | how many threads the processor runs at once |
| `processor() -> str` | its name, as it gives it itself |
| `kernels() -> str` | which kernels tensors use on it, `"avx2-vnni"` for example (docs/tuning.md); `""` in a program without tensors |
| `peak_memory() -> i64` | the most memory the program has had in RAM so far, in bytes, mapped files included |
| `free_memory() -> i64` | how much memory the program could still get without others having to give theirs away, in bytes; 0 if the system does not say. The limit of a container counts |
| `exit(code)` | end the program now; 0 means that it went well |

Arguments and variables are read as UTF-8 on every platform (on Windows through the UTF-16 APIs).
