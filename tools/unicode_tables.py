"""Write stdlib/orb/text/unicode_data.scep: what the tokenizer has to know about characters.

The kinds (letter, number, blank) come from the `tokenizers` package itself, because its Unicode
version is newer than Python's: a letter that only one side knows would split a text differently.
The normal form NFC comes from Python's `unicodedata`, without what is too new for `tokenizers`, and
after checking that the two agree on every character, every pair and the order of all marks.

Usage: python tools/unicode_tables.py [--check]     (--check: only say whether the file is current)
"""

from __future__ import annotations

import sys
import unicodedata
from pathlib import Path

from tokenizers import Regex, __version__, normalizers, pre_tokenizers

OUT = Path(__file__).resolve().parent.parent / "stdlib" / "orb" / "text" / "unicode_data.scep"
EVERY = [c for c in range(0x110000) if not 0xD800 <= c < 0xE000]
STEP = 4096
OTHER, LETTER, NUMBER, BLANK, DIGIT_ONLY = range(5)


def matching(pattern: str) -> set[int]:
    """The characters that the regular expressions of `tokenizers` count as `pattern`."""
    split = pre_tokenizers.Split(Regex(pattern), "removed")
    out: set[int] = set()
    for i in range(0, len(EVERY), STEP):
        part = EVERY[i : i + STEP]
        kept: set[int] = set()
        for _, (a, b) in split.pre_tokenize_str("".join(map(chr, part))):
            kept.update(range(a, b))
        out.update(c for k, c in enumerate(part) if k not in kept)
    return out


def digits() -> set[int]:
    """The characters that the pre-tokenizer `Digits` cuts out (SmolLM2)."""
    split = pre_tokenizers.Digits(individual_digits=True)
    out: set[int] = set()
    for i in range(0, len(EVERY), STEP):
        part = EVERY[i : i + STEP]
        for _, (a, b) in split.pre_tokenize_str("".join(f"a{chr(c)}a" for c in part)):
            if b - a == 1 and a % 3 == 1:
                out.add(part[a // 3])
    return out


def kinds() -> list[int]:
    """Runs of characters of one kind: length * 8 + kind."""
    letters, numbers, blanks = matching(r"\p{L}"), matching(r"\p{N}"), matching(r"\s")
    single = digits()
    assert numbers <= single and not single & (letters | blanks)
    of = {c: DIGIT_ONLY for c in single}
    of |= {c: NUMBER for c in numbers} | {c: LETTER for c in letters} | {c: BLANK for c in blanks}
    runs: list[list[int]] = []
    for c in range(0x110000):
        kind = of.get(c, OTHER)
        if runs and runs[-1][1] == kind:
            runs[-1][0] += 1
        else:
            runs.append([1, kind])
    return [n * 8 + kind for n, kind in runs[:-1]]  # everything after the last run is OTHER


def normal_forms() -> tuple[list[int], list[int], list[int]]:
    """Combining classes (steps, class), pairs (step, first, second) that are put together, and
    decompositions (step, first, second or 0) that are never undone."""
    nfc, nfd = normalizers.NFC().normalize_str, normalizers.NFD().normalize_str
    # A mark moves before U+0345 (class 240) or behind U+0334 (class 1). `tokenizers` has an older
    # Unicode version for this: it does not move marks that are newer.
    marks = [c for c in EVERY if nfc(f"ب{chr(c)}̴")[-1] != "̴" or nfc(f"بͅ{chr(c)}")[-1] == "ͅ"]
    classes = {c: unicodedata.combining(chr(c)) for c in marks if unicodedata.combining(chr(c))}
    # The others are always taken apart into marks (U+0F73, U+0F75, U+0F81).
    assert all(c in classes or nfc(chr(c)) != chr(c) for c in marks)
    pairs, one_way, unknown = [], [], []
    last_pair = last_one = 0
    for c in EVERY:
        assert nfc(chr(c)) == unicodedata.normalize("NFC", chr(c)), hex(c)
        text = unicodedata.decomposition(chr(c))
        if not text or text.startswith("<"):
            continue
        parts = [int(x, 16) for x in text.split()]
        if len(parts) == 2 and nfd(chr(c)) == chr(c):
            unknown.append(c)  # a pair of Unicode that `tokenizers` does not know
            continue
        if len(parts) == 2 and unicodedata.normalize("NFC", chr(c)) == chr(c):
            assert nfc("".join(map(chr, parts))) == chr(c), hex(c)
            pairs += [c - last_pair, *parts]
            last_pair = c
        else:
            one_way += [c - last_one, *parts, *([0] if len(parts) == 1 else [])]
            last_one = c
    assert unknown in ([], [0x11938]), unknown
    # Does it agree about the order of the marks? One mark of every class stands for its class.
    example = {v: chr(min(c for c in classes if classes[c] == v)) for v in set(classes.values())}
    for c in classes:
        for v, mark in example.items():
            text = f"ب{mark}{chr(c)}"
            assert nfc(text) == unicodedata.normalize("NFC", text), (hex(c), v)
    steps, last = [], 0
    for c, v in classes.items():
        steps += [c - last, v]
        last = c
    return steps, pairs, one_way


def function(name: str, about: str, numbers: list[int]) -> str:
    lines, line = [], ""
    for n in numbers:
        if len(line) + len(str(n)) > 104:
            lines.append(line)
            line = ""
        line += f"{n} "
    lines.append(line)
    body = "".join(f'        "{x}",\n' for x in lines)
    return f"\n\n## {about}\ndef {name}() -> list[str]:\n    return [\n{body}    ]\n"


def main() -> int:
    classes, pairs, one_way = normal_forms()
    text = (
        "# orb.text.unicode_data: written by tools/unicode_tables.py, not by hand.\n"
        f"# From tokenizers {__version__} and Unicode {unicodedata.unidata_version} (NFC).\n"
    )
    text += function(
        "kinds",
        "Runs of characters of one kind, from character 0 on: length * 8 + kind.",
        kinds(),
    )
    text += function(
        "classes",
        "Combining classes: steps from one character to the next, and its class.",
        classes,
    )
    text += function(
        "pairs",
        "Step to the character, and the two characters that it is put together from.",
        pairs,
    )
    text += function(
        "one_way",
        "The same for characters that are only taken apart; 0: there is no second.",
        one_way,
    )
    if "--check" in sys.argv:
        same = OUT.is_file() and OUT.read_text(encoding="utf-8") == text
        print(f"{OUT.name}:", "current" if same else "not what tools/unicode_tables.py writes")
        return 0 if same else 1
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8", newline="\n")
    print(f"{OUT.name}: {len(text) / 1000:.0f} KB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
