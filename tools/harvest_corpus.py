"""Collect every program the prototype's own test-suite feeds to the compiler into tests/corpus/.

The prototype has ~400 tests, each with a small Scepter program built to hit one rule (a lexer
error, an overload of `match`, a type mismatch ...). Those programs are a ready-made corpus for the
differential test (`tools/frontend_diff.py`): the Rust compiler must give the same answer on each of
them as the prototype does. Run this again whenever the prototype tests change.

Usage: python tools/harvest_corpus.py
"""

from __future__ import annotations

import hashlib
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "prototype"))

from scepter_proto import source as source_module  # noqa: E402

CORPUS = ROOT / "tests" / "corpus"
MAX_BYTES = 6000


def main() -> int:
    seen: dict[str, str] = {}
    original_init = source_module.Source.__init__

    def recording_init(self, name: str, text: str) -> None:  # type: ignore[no-untyped-def]
        original_init(self, name, text)
        # Examples are already in examples/; keep only the programs the tests build themselves.
        if not name.endswith("_.scep") and len(text) <= MAX_BYTES and text.strip():
            normalized = text.replace("\r\n", "\n").replace("\r", "\n")
            seen.setdefault(hashlib.sha1(normalized.encode()).hexdigest(), normalized)

    source_module.Source.__init__ = recording_init  # type: ignore[method-assign]
    try:
        code = pytest.main(
            ["-q", "-x", "-p", "no:cacheprovider", str(ROOT / "prototype" / "tests")]
        )
    finally:
        source_module.Source.__init__ = original_init  # type: ignore[method-assign]
    if code != 0:
        print("the prototype tests must pass first", file=sys.stderr)
        return 1

    examples = {
        p.read_text(encoding="utf-8").replace("\r\n", "\n")
        for p in (ROOT / "examples").glob("*.scep")
    }
    texts = sorted(t for t in seen.values() if t not in examples)
    CORPUS.mkdir(parents=True, exist_ok=True)
    for old in CORPUS.glob("*.scep"):
        old.unlink()
    for i, text in enumerate(texts, start=1):
        (CORPUS / f"c{i:04d}.scep").write_bytes(text.encode("utf-8"))
    write_expected(texts)
    print(f"harvest_corpus: wrote {len(texts)} programs to {CORPUS.relative_to(ROOT)}")
    return 0


def write_expected(texts: list[str]) -> None:
    """The prototype's answer for every program, for the Rust test (`cargo test` has no Python).

    One section per program: a header with the name and the exit code, then what `scepter check`
    prints (`ok`, or the diagnostics exactly as they appear on stderr)."""
    sys.path.insert(0, str(ROOT / "tools"))
    import frontend_diff

    parts = []
    for i, text in enumerate(texts, start=1):
        name = f"c{i:04d}.scep"
        code, out, err = frontend_diff.proto(name, text, "check")
        parts.append(f"=== {name} exit {code}\n{out}{err}")
    (CORPUS / "expected_check.txt").write_bytes("".join(parts).encode("utf-8"))


if __name__ == "__main__":
    sys.exit(main())
