"""skills/scepter/SKILL.md: every program in it has to run and print what it says.

A block that starts with ```python is a whole program. Its lines `# prints: ...` are what it writes.
The functions in the table of the library are compared with the library, and what the skill says
Scepter does not have is tried too: it has to be an error.

Usage: python tools/skill_test.py [FILE.md ...]
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from scep_test import BUILT, EXE, ROOT

SKILL = ROOT / "skills" / "scepter" / "SKILL.md"
PRINTS = re.compile(r"^\s*# prints: ?(.*)$", re.MULTILINE)
MOST_LINES = 500


def scepter(*args: str) -> subprocess.CompletedProcess[str]:
    env = {**os.environ, "SCEPTER_CACHE": os.environ.get("SCEPTER_CACHE", str(BUILT / "cache"))}
    env.setdefault("SCEPTER_PYTHON", sys.executable)
    command = [str(EXE), *args]
    return subprocess.run(command, capture_output=True, text=True, encoding="utf-8", env=env)


def programs(file: Path, folder: Path) -> list[str]:
    problems = []
    text = file.read_text(encoding="utf-8")
    blocks = re.findall(r"^```python\n(.*?)^```", text, re.MULTILINE | re.DOTALL)
    for i, block in enumerate(blocks):
        path = folder / f"{file.stem}_{i}.scep"
        path.write_text(block, encoding="utf-8", newline="\n")
        done = scepter("run", str(path))
        wanted = "\n".join(PRINTS.findall(block))
        if done.returncode != 0 or done.stdout.strip() != wanted.strip() or not wanted:
            first = block.strip().split("\n")[0]
            problems.append(f"block {i + 1} ({first}): wanted {wanted!r}, got {done}")
        if "@property_test" in block and scepter("test", str(path)).returncode != 0:
            problems.append(f"block {i + 1}: a property test fails")
    if not blocks:
        problems.append("there are no programs in it")
    return problems


def names(file: Path) -> list[str]:
    """What the table of the library says: the names are there, with these results."""
    problems = []
    text = file.read_text(encoding="utf-8")
    for module, row in re.findall(r"^\| `(std\.\w+)` \| (.*) \|$", text, re.MULTILINE):
        source = (ROOT / "stdlib" / (module.replace(".", "/") + ".scep")).read_text("utf-8")
        for code in re.findall(r"`([^`]*)`", row):
            signature = re.fullmatch(r"(?:\w\.)?(\w+)\((.*)\)(?: -> (.+))?", code)
            if signature is None:  # `sin cos tan`, `PI`
                for name in re.findall(r"[A-Za-z_]\w+", code):
                    known = re.search(rf"^(def )?{name}\b", source, re.MULTILINE)
                    if not known and name not in (
                        "abs",
                        "min",
                        "max",
                        "sqrt",
                        "f64",
                        "list",
                        "i64",
                    ):
                        problems.append(f"{module} has no {name}")
                continue
            name, given, result = signature.groups()
            real = re.search(rf"^ *def {name}\((.*?)\)(?: -> (.+?))?:", source, re.MULTILINE)
            if real is None:
                problems.append(f"{module} has no {name}")
                continue
            wanted = [p for p in real[1].split(", ") if p and p != "self"]
            if len(wanted) != len([p for p in given.split(", ") if p]):
                problems.append(f"{module}.{name} takes ({real[1]})")
            # Where the result is a struct of the library, the table shows what it can do.
            if (result or "") != (real[2] or "") and not (result is None and real[2]):
                problems.append(f"{module}.{name} gives {real[2]}, not {result}")
    return problems


# What the table "What is different from Python" says: each of these has to be an error.
NOT_THERE = [
    "def f(a, b):\n    pass\n\n\nf(1, 2)",
    "def f(a: i64 = 1):\n    pass\n\n\nf()",
    "def f(a: i64):\n    pass\n\n\nf(a=1)",
    'x = 1\nx = "a"',
    "xs = []\nprint(xs)",
    'd = {"a": 1}\nprint(d)',
    "t = (1, 2)\nprint(t)",
    "a, b = 1, 2",
    "print([x * 2 for x in [1, 2]])",
    "f = lambda x: x",
    "print(1 in [1, 2])",
    "print(sum([1, 2]))",
    "xs = [1]\nif xs:\n    pass",
    "n = 1\nif n:\n    pass",
    "print(1 / 2)",
    "n = 2\nprint(n * 1.5)",
    'x = 1\nprint(f"{x}")',
    "print('a')",
    's = "abc"\nprint(s[0])',
    's = "abc"\nprint(s.upper())',
    "xs = [1, 2, 3]\nprint(xs[1:2])",
    "raise ValueError",
    "class A:\n    pass",
    "import std.math as m",
    'print("a", end="")',
    "x = input()",
    "assert True",
    "print([1] == [1])",
    "print(1 < 2 < 3)",
    "def f():\n    def g():\n        pass\n\n\nf()",
    "def f():\n    pass\n\n\ng = f\ng()",
    "try:\n    print(1)\nexcept:\n    pass",
    "par for i in range(9):\n    print(i)",
]


def not_there(folder: Path) -> list[str]:
    problems = []
    for i, text in enumerate(NOT_THERE):
        path = folder / f"not_{i}.scep"
        path.write_text(text + "\n", encoding="utf-8", newline="\n")
        done = scepter("check", str(path))
        if done.returncode != 65:
            problems.append(f"this is no error: {text!r} ({done.returncode})")
    return problems


def main() -> int:
    failed = 0
    with tempfile.TemporaryDirectory(prefix="scepter skill ", ignore_cleanup_errors=True) as d:
        for file in [Path(a) for a in sys.argv[1:]] or [SKILL]:
            problems = programs(file, Path(d)) + names(file)
            if file.name == SKILL.name:
                problems += not_there(Path(d))
            lines = file.read_text(encoding="utf-8").count("\n")
            if lines > MOST_LINES:
                problems.append(f"{lines} lines: an agent reads all of it, so keep it short")
            print(f"{'FAIL' if problems else 'PASS'}  {file.name} ({lines} lines)")
            for p in problems:
                print(f"      {p}")
            failed += bool(problems)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
