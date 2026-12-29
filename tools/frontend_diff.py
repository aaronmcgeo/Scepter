"""Differential test of the front end: the Rust compiler against the Python prototype.

For every `.scep` file it runs the prototype (in this process) and `scepter check --dump-tokens` /
`--dump-ast` and requires the two to agree on stdout, stderr and the exit code. With `--fuzz N` it
also mutates the example programs (one random byte or line change, seeded) and compares those too:
that exercises every lexer and parser error path with inputs nobody wrote by hand.

Usage: python tools/frontend_diff.py [--fuzz N] [--seed S] [files...]
Exit code 0 only if every comparison agrees.
"""

from __future__ import annotations

import argparse
import contextlib
import io
import os
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "prototype"))

from scepter_proto.checker import check  # noqa: E402
from scepter_proto.debug import dump_ast, dump_tokens  # noqa: E402
from scepter_proto.diagnostics import CompileError, render  # noqa: E402
from scepter_proto.lexer import lex  # noqa: E402
from scepter_proto.modules import SourceMap, load_program  # noqa: E402
from scepter_proto.parser import parse  # noqa: E402
from scepter_proto.source import Source  # noqa: E402
from scepter_proto.tokens import KEYWORDS, RESERVED  # noqa: E402

EXE = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")


# The prototype is frozen at v0.2: programs with tensors, `grad`, `with` or `?` follow spec v0.3,
# which only the compiler implements.
# And with Python in Scepter (v0.6): `as` is a keyword, and all keywords are names after a
# point and in front of the `=` of an argument.
WORD = "(?:" + "|".join([*KEYWORDS, *RESERVED]) + ")"
NEWER = re.compile(
    r"\bTensor\[|\bgrad\(|\bwith\b|\?|\bas\b|\bpython\b"
    rf"|\.[ ]*{WORD}\b|[(,][ ]*{WORD}[ ]*=(?!=)"
)
TEXT = re.compile(r'#.*|"[^"\n]*"')


def newer(source: str) -> bool:
    return bool(NEWER.search(TEXT.sub("", source)))


def proto(name: str, text: str, mode: str) -> tuple[int, str, str]:
    """Run the prototype front end: (exit code, stdout, stderr) like `python -m scepter_proto`."""
    source = Source(name, text)
    smap = SourceMap()
    smap.add(source)
    err = io.StringIO()
    try:
        tokens = lex(source)
        if mode == "tokens":
            return 0, dump_tokens(tokens) + "\n", ""
        if mode == "check":
            module, _ = load_program(source, smap)
            check(module, source)
            return 0, "ok\n", ""
        return 0, dump_ast(parse(tokens, source)) + "\n", ""
    except CompileError as e:
        for d in e.diagnostics:
            err.write(render(d, smap.for_span(d.span)) + "\n\n")
        if len(e.diagnostics) > 1:
            err.write(f"error: could not run `{name}` because of {len(e.diagnostics)} errors\n")
        return 65, "", err.getvalue()


def native(path: Path, mode: str, name: str) -> tuple[int, str, str]:
    flags = {"tokens": ["--dump-tokens"], "ast": ["--dump-ast"], "check": []}[mode]
    proc = subprocess.run(
        [str(EXE), "check", name, *flags],
        cwd=path.parent,
        # The guesses about what was meant are not in the prototype (docs/mistakes.md tests them).
        env=os.environ | {"SCEPTER_GUESS": "0"},
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=20,
    )
    return proc.returncode, proc.stdout.replace("\r\n", "\n"), proc.stderr.replace("\r\n", "\n")


def compare(name: str, text: str, tmp: Path) -> list[str]:
    """Return the list of disagreements for one program (empty: they agree)."""
    if newer(text):
        return []
    # Python's text mode turns \r\n and \r into \n; the Rust driver does the same.
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    (tmp / name).write_bytes(text.encode("utf-8"))
    problems = []
    for mode in ("tokens", "ast", "check"):
        want = proto(name, text, mode)
        if "statement not allowed at the top level" in want[2]:
            continue  # allowed since v0.6 (DQ-75)
        got = native(tmp / name, mode, name)
        if want != got:
            problems.append(f"{name} [{mode}]: prototype {want[0]}, native {got[0]}")
            for label, a, b in zip(("stdout", "stderr"), want[1:], got[1:], strict=True):
                if a != b:
                    problems.append(f"  {label} differs:\n--- prototype\n{a}\n--- native\n{b}")
    return problems


def mutate(text: str, rng: random.Random) -> str:
    """One small random change: edit one character, or drop, duplicate or indent a line."""
    if not text:
        return text
    kind = rng.choice(["del", "dup", "replace", "dropline", "dupline", "indent", "insert"])
    if kind in ("dropline", "dupline", "indent"):
        lines = text.split("\n")
        i = rng.randrange(len(lines))
        if kind == "dropline":
            del lines[i]
        elif kind == "dupline":
            lines.insert(i, lines[i])
        else:
            lines[i] = (" " * rng.choice([1, 2, 3, 4])) + lines[i]
        return "\n".join(lines)
    i = rng.randrange(len(text))
    if kind == "del":
        return text[:i] + text[i + 1 :]
    if kind == "dup":
        return text[:i] + text[i] + text[i:]
    junk = rng.choice("()[]{}:,.\"'\\#@$?!~`;|&^%=<>+-*/ \t\n_0123456789abcXYZ")
    if kind == "replace":
        return text[:i] + junk + text[i + 1 :]
    return text[:i] + junk + text[i:]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fuzz", type=int, default=0, help="number of mutated programs to compare")
    ap.add_argument("--seed", type=int, default=2026)
    ap.add_argument("files", nargs="*")
    args = ap.parse_args()

    if not EXE.exists():
        print(f"error: build the compiler first (missing {EXE})", file=sys.stderr)
        return 2
    files = [Path(f) for f in args.files] or sorted(
        [
            *(ROOT / "examples").glob("*.scep"),
            *(ROOT / "tests" / "conformance").glob("*.scep"),
            *(ROOT / "tests" / "corpus").glob("*.scep"),
        ]
    )
    rng = random.Random(args.seed)
    problems: list[str] = []
    count = 0
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        sources = []
        for path in files:
            text = path.read_text(encoding="utf-8")
            sources.append((path.name, text))
            problems += compare(path.name, text, tmp)
            count += 1
        for n in range(args.fuzz):
            name, text = rng.choice(sources)
            mutated = text
            for _ in range(rng.choice([1, 1, 2, 3])):
                mutated = mutate(mutated, rng)
            problems += compare(f"fuzz_{n}.scep", mutated, tmp)
            count += 1
            if problems and len(problems) > 30:
                break
    with contextlib.suppress(BrokenPipeError):
        for p in problems[:40]:
            print(p)
        print(f"frontend_diff: {count} programs compared, {len(problems)} disagreement lines")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
