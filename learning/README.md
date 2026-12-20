# Learning exercises (Phase 0)

The tests are the spec. The indent lexer, both calculators and micrograd have reference solutions
with a `STUDY.md` each (autonomous mode, see CLAUDE.md). pylox is still yours: follow the book.
Unimplemented Python code shows as **skipped**.

| Exercise | Study guide | Book | Run its tests |
| --- | --- | --- | --- |
| [indent-lexer](indent-lexer/) | Module 2.2 | – | `.venv\Scripts\python.exe -m pytest learning/indent-lexer` |
| [calculator/python](calculator/python/) | Module 2.9 | – | `.venv\Scripts\python.exe -m pytest learning/calculator/python` |
| [calculator/rust](calculator/rust/) | Module 5 | Rust Book ch. 1 to 10 | `cargo test -p calc` |
| [lox](lox/) | Module 2 | *Crafting Interpreters* part 2, ch. 4 to 13 | `python tasks.py lox --upto 13` |
| [micrograd](micrograd/) | Module 4 | – | `.venv\Scripts\python.exe -m pytest learning/micrograd` |

Order: indent-lexer → calculator/python → lox → micrograd → calculator/rust (see PROGRESS.md).

Everything at once: `python tasks.py test`.
