# Files, input, arguments

```python
from std import fs
from std.env import args

match fs.write_text("guide_notes.txt", "one\ntwo\n"):
    case Ok(_):
        pass
    case Err(why):
        print(why)
match fs.read_lines("guide_notes.txt"):
    case Ok(lines):
        print(len(lines), lines)
    case Err(why):
        print(why)
match fs.read_text("no such file.txt"):
    case Ok(text):
        print(text)
    case Err(_):
        print("it is not there")
print(len(args()), fs.exists("guide_notes.txt"))
match fs.remove("guide_notes.txt"):
    case Ok(_):
        print("removed")
    case Err(why):
        print(why)
# prints: 2 ["one", "two"]
# prints: it is not there
# prints: 0 True
# prints: removed
```

| | |
| --- | --- |
| `fs.read_text(path)` `fs.read_lines(path)` | a whole file |
| `fs.write_text(path, text)` `fs.append_text(path, text)` | write it, or add at its end |
| `fs.open(path, "r")` | a file that stays open; close it with `with`: `scepter guide with` |
| `read_line()` from `std.io` | a line from the keyboard, as an `Option`: `Nothing` at the end |
| `write(text)` from `std.io` | print without a new line |
| `args()` `exit(code)` from `std.env` | the arguments of the program, and ending it |
| `now_ns()` `stopwatch()` `today()` from `std.time` | clocks |
| `rng(seed)` from `std.random` | random numbers: `r.between(1, 6)`, `r.uniform()` |

Nearly everything with files gives a `Result`, because a file can be missing.
