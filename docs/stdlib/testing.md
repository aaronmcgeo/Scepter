# std.testing

Values for property tests ([docs/testing.md](../testing.md)), for functions with `@generator`. In a program that is not run by `scepter test`, they give the simplest value.

| Name | |
| --- | --- |
| `integer(low, high) -> i64` | a whole number, both ends included (`low` if `high` is less); the simplest is the closest to 0 |
| `number() -> f64` | a finite number of any size |
| `between(low, high) -> f64` | a number between these |
| `flag() -> bool` | |
| `text() -> str` | |
| `more(count) -> bool` | another item for a list that has `count`? `while more(len(xs)):` |
