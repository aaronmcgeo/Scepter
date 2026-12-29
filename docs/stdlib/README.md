# The Scepter standard library (v0.2)

Modules are imported like any other module (`import std.string`, `from std.math import PI`). They
are written in Scepter (`stdlib/std/*.scep`) and built into the compiler, so an installed `scepter`
needs no extra files. The few things Scepter cannot do by itself (system calls, libm, byte access
to strings) are *intrinsics*: functions named `__something`, listed in `stdlib/intrinsics.txt`.
They are internal: use the module that wraps them.

| Page | What |
| --- | --- |
| [list.md](list.md) | list methods: `pop`, `insert`, `remove`, `sort` ... (built in, no import) |
| [map.md](map.md) | `dict[K, V]` and `set[T]` (built in, no import) |
| [string.md](string.md) | `std.string`: find, split, join, replace, strip, parse numbers |
| [fmt.md](fmt.md) | `std.fmt`: fixed decimals, padding, hex, thousands |
| [math.md](math.md) | `std.math`: constants, trigonometry, logarithms, rounding |
| [io.md](io.md) | `std.io`: standard input, standard error |
| [fs.md](fs.md) | `std.fs`: text files |
| [time.md](time.md) | `std.time`: clock, sleep, stopwatch |
| [random.md](random.md) | `std.random`: seeded PCG32 |
| [env.md](env.md) | `std.env`: program arguments, environment variables |
| [testing.md](testing.md) | `std.testing`: values for property tests |
| [python.md](python.md) | `std.python`: exceptions of Python as values, structs as dicts |

Not in v0.2: `map`/`filter`/`reduce` (they need function values and generics, Phase 4) and
f-strings (DQ-04; use `std.fmt` and `+`). Every function behaves the same in the prototype and in
compiled programs; `tests/stdlib/` checks that on both backends.
