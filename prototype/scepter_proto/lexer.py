"""Lexer: source text to tokens (milestone M1).

The lexer turns characters into tokens: names, numbers, strings, operators, and the three
structural tokens NEWLINE, INDENT and DEDENT. It follows the decisions in docs/syntax-spec-v0.md:

- DQ-01  spaces only, any consistent width. The core algorithm is the stack of open indentation
         widths from learning/indent-lexer/indent_lexer.py (copied and extended here).
- DQ-02  `#` starts a comment that runs to the end of the line.
- DQ-03  numbers: `1_000`, `0xFF`, `0b101`, `0o17`, `3.14`, `1e-3`, with optional type suffix.
- DQ-04  strings: double quotes, escapes \\n \\t \\\\ \\" \\0, raw strings r"...", one line only.
- DQ-05  newlines and indentation are ignored inside ( ), [ ] and { }.
- DQ-06  keywords, and reserved words that may not be used as names.

Errors are E01xx and stop the lexer at the first problem (it raises CompileError).
"""

from __future__ import annotations

import re
import string

from .diagnostics import CompileError, Diagnostic
from .source import Source, Span
from .tokens import (
    FLOAT_SUFFIXES,
    INT_SUFFIXES,
    KEYWORDS,
    OPERATORS,
    RESERVED,
    Token,
    TokenKind,
)

IDENT_START = frozenset(string.ascii_letters + "_")
IDENT_CHARS = IDENT_START | frozenset(string.digits)
DIGITS = frozenset(string.digits)

ESCAPES = {"n": "\n", "t": "\t", "\\": "\\", '"': '"', "0": "\0"}

# What is allowed in the digits of each kind of literal. "_" separators are checked afterwards.
BASE_DIGITS = {
    16: frozenset(string.hexdigits),
    2: frozenset("01"),
    8: frozenset("01234567"),
}
BASE_NAMES = {16: "hexadecimal", 2: "binary", 8: "octal"}
PREFIX_BASE = {"x": 16, "b": 2, "o": 8}

# A valid decimal literal: groups of digits joined by single underscores, optional fraction and
# optional exponent. Anything the scanner collected that does not match is a bad separator.
DECIMAL_RE = re.compile(r"\d+(_\d+)*(\.\d+(_\d+)*)?([eE][+-]?\d+(_\d+)*)?")
DIGITS_RE = {
    16: re.compile(r"[0-9a-fA-F]+(_[0-9a-fA-F]+)*"),
    2: re.compile(r"[01]+(_[01]+)*"),
    8: re.compile(r"[0-7]+(_[0-7]+)*"),
}

OPENERS = {"(": ")", "[": "]", "{": "}"}


def lex(source: Source) -> list[Token]:
    """Turn `source` into tokens, ending with EOF. Raises CompileError on the first lexical error."""
    return _Lexer(source).run()


class _Lexer:
    def __init__(self, source: Source) -> None:
        self.source = source
        self.tokens: list[Token] = []
        # The indentation stack from the Phase 0 exercise: the width of every open block.
        # The bottom entry, 0, is the top level and is never popped.
        self.indents = [0]
        # Open brackets, innermost last: (the bracket character, where it was opened).
        self.brackets: list[tuple[str, Span]] = []
        # True while the current logical line has produced tokens but no NEWLINE yet.
        self.pending_newline = False

    # ---- helpers ----

    def fail(self, code: str, title: str, span: Span, label: str = "", help: str = "") -> None:
        raise CompileError([Diagnostic(code, title, span, label, help)])

    def emit(self, kind: TokenKind, text: str, span: Span, value=None, suffix: str = "") -> None:
        self.tokens.append(Token(kind, text, span, value, suffix))
        if kind not in (TokenKind.INDENT, TokenKind.DEDENT):
            self.pending_newline = True

    # ---- the main loop ----

    def run(self) -> list[Token]:
        text = self.source.text
        offset = 0  # offset of the start of the current line in the whole file
        lines = text.split("\n")
        if lines and lines[-1] == "":  # the file ended with "\n": no phantom last line
            lines.pop()
        for line_no, raw in enumerate(lines, start=1):
            self.lex_line(line_no, offset, raw.rstrip("\r"))
            offset += len(raw) + 1

        if self.brackets:
            char, span = self.brackets[-1]
            self.fail("E0107", f"unclosed '{char}'", span, "this bracket is never closed")
        end = self.source.span(len(text), len(text))
        # End of file: close every block that is still open (one DEDENT each), then EOF.
        while len(self.indents) > 1:
            self.indents.pop()
            self.tokens.append(Token(TokenKind.DEDENT, "", end))
        self.tokens.append(Token(TokenKind.EOF, "", end))
        return self.tokens

    def lex_line(self, line_no: int, start: int, line: str) -> None:
        n = len(line)
        j = 0
        while j < n and line[j] in " \t":
            j += 1
        # Blank, whitespace-only and comment-only lines produce no tokens, and never change the
        # indentation. (We skip them BEFORE looking at the indentation, like the Phase 0 lexer.)
        if j == n or line[j] == "#":
            return

        if not self.brackets:  # only the first line of a logical line has meaningful indentation
            if "\t" in line[:j]:
                col = line.index("\t")
                self.fail(
                    "E0101",
                    "tab in indentation",
                    Span(line_no, col + 1, start + col, start + col + 1),
                    "tabs are not allowed here",
                    "indent with spaces",
                )
            self.handle_indent(line_no, start, j)

        self.scan(line, line_no, start, j)

        if not self.brackets and self.pending_newline:  # the logical line is complete
            last = self.tokens[-1].span
            width = last.end - last.start
            end = Span(last.line, last.col + width, last.end, last.end)
            self.tokens.append(Token(TokenKind.NEWLINE, "", end))
            self.pending_newline = False

    def handle_indent(self, line_no: int, start: int, width: int) -> None:
        """Compare this line's indentation with the stack and emit INDENT / DEDENT tokens."""
        span = Span(line_no, 1, start, start + width)
        if width > self.indents[-1]:
            self.indents.append(width)  # deeper: one INDENT, however many spaces deeper
            self.tokens.append(Token(TokenKind.INDENT, "", span))
            return
        while width < self.indents[-1]:  # shallower: one DEDENT per block closed
            self.indents.pop()
            self.tokens.append(Token(TokenKind.DEDENT, "", span))
        if width != self.indents[-1]:  # it must land on a block that is still open
            self.fail(
                "E0102",
                "unindent does not match any outer indentation level",
                span,
                "this indentation was never opened",
                "use the same indentation as an enclosing block",
            )

    # ---- scanning the tokens of one line ----

    def scan(self, line: str, line_no: int, start: int, j: int) -> None:
        n = len(line)
        while j < n:
            c = line[j]
            if c in " \t":
                j += 1
            elif c == "#":
                break  # the rest of the line is a comment
            elif c in DIGITS:
                j = self.number(line, line_no, start, j)
            elif c == '"':
                j = self.string(line, line_no, start, j, raw=False)
            elif c == "r" and j + 1 < n and line[j + 1] == '"':
                j = self.string(line, line_no, start, j, raw=True)
            elif c in IDENT_START:
                j = self.name(line, line_no, start, j)
            else:
                j = self.operator(line, line_no, start, j)

    def span(self, line_no: int, start: int, a: int, b: int) -> Span:
        return Span(line_no, a + 1, start + a, start + b)

    def name(self, line: str, line_no: int, start: int, j: int) -> int:
        k = j
        while k < len(line) and line[k] in IDENT_CHARS:
            k += 1
        word = line[j:k]
        span = self.span(line_no, start, j, k)
        if word in KEYWORDS:
            self.emit(KEYWORDS[word], word, span)
        elif word in RESERVED:
            self.fail(
                "E0108",
                f"`{word}` is a reserved word",
                span,
                "reserved for a future version of Scepter",
                "choose another name",
            )
        else:
            self.emit(TokenKind.NAME, word, span)
        return k

    def operator(self, line: str, line_no: int, start: int, j: int) -> int:
        for length in (3, 2, 1):  # longest match first: "**=" before "**" before "*"
            text = line[j : j + length]
            kind = OPERATORS.get(text)
            if kind is not None and len(text) == length:
                span = self.span(line_no, start, j, j + length)
                self.track_brackets(text, span)
                self.emit(kind, text, span)
                return j + length
        self.fail(
            "E0106",
            f"unexpected character {line[j]!r}",
            self.span(line_no, start, j, j + 1),
            "Scepter does not use this character here",
        )
        return j  # unreachable: fail() raises

    def track_brackets(self, text: str, span: Span) -> None:
        """Keep the stack of open brackets (DQ-05: no NEWLINE or INDENT while it is not empty)."""
        if text in OPENERS:
            self.brackets.append((text, span))
        elif text in OPENERS.values():
            if not self.brackets:
                self.fail("E0107", f"unmatched '{text}'", span, "there is nothing to close")
            opener, _ = self.brackets.pop()
            if OPENERS[opener] != text:
                self.fail(
                    "E0107", f"mismatched '{text}'", span, f"expected '{OPENERS[opener]}' here"
                )

    # ---- strings (DQ-04) ----

    def string(self, line: str, line_no: int, start: int, j: int, raw: bool) -> int:
        n = len(line)
        k = j + (2 if raw else 1)  # skip the opening quote (and the `r` of a raw string)
        chars: list[str] = []
        while k < n:
            c = line[k]
            if c == '"':
                text = line[j : k + 1]
                self.emit(
                    TokenKind.STRING, text, self.span(line_no, start, j, k + 1), "".join(chars)
                )
                return k + 1
            if c == "\\" and not raw:
                if k + 1 >= n:
                    break  # a backslash at the end of the line: unterminated
                esc = line[k + 1]
                if esc not in ESCAPES:
                    self.fail(
                        "E0104",
                        f"unknown escape `\\{esc}`",
                        self.span(line_no, start, k, k + 2),
                        'valid escapes are \\n \\t \\\\ \\" \\0',
                        'use r"..." if you want backslashes kept as they are',
                    )
                chars.append(ESCAPES[esc])
                k += 2
            else:
                chars.append(c)  # in a raw string a backslash is just a character
                k += 1
        self.fail(
            "E0103",
            "unterminated string",
            self.span(line_no, start, j, n),
            "this string has no closing quote on its line",
            "strings must end on the line where they start",
        )
        return n  # unreachable

    # ---- numbers (DQ-03) ----

    def number(self, line: str, line_no: int, start: int, j: int) -> int:
        n = len(line)
        base = 10
        is_float = False

        if line[j] == "0" and j + 1 < n and line[j + 1] in PREFIX_BASE:
            # 0x..., 0b... or 0o...
            base = PREFIX_BASE[line[j + 1]]
            allowed = BASE_DIGITS[base] | {"_"}
            body_start = k = j + 2
            while k < n and line[k] in allowed:
                k += 1
            body = line[body_start:k]
            if not DIGITS_RE[base].fullmatch(body):
                self.fail(
                    "E0105",
                    f"invalid {BASE_NAMES[base]} literal",
                    self.span(line_no, start, j, max(k, j + 2)),
                    "expected digits, with single `_` between groups",
                )
            if k < n and line[k] in DIGITS:  # for example 0b102
                self.fail(
                    "E0105",
                    f"invalid digit {line[k]!r} in {BASE_NAMES[base]} literal",
                    self.span(line_no, start, j, k + 1),
                )
            value: int | float = int(body.replace("_", ""), base)
        else:
            k = j
            while k < n and (line[k] in DIGITS or line[k] == "_"):
                k += 1
            if k + 1 < n and line[k] == "." and line[k + 1] in DIGITS:  # a fraction
                is_float = True
                k += 1
                while k < n and (line[k] in DIGITS or line[k] == "_"):
                    k += 1
            if k < n and line[k] in "eE":  # an exponent, only if digits really follow
                m = k + 1
                if m < n and line[m] in "+-":
                    m += 1
                if m < n and line[m] in DIGITS:
                    is_float = True
                    k = m
                    while k < n and (line[k] in DIGITS or line[k] == "_"):
                        k += 1
            body = line[j:k]
            if not DECIMAL_RE.fullmatch(body):
                self.fail(
                    "E0105",
                    "invalid number literal",
                    self.span(line_no, start, j, k),
                    "`_` may only sit between digits, one at a time",
                )
            clean = body.replace("_", "")
            value = float(clean) if is_float else int(clean)

        # An optional type suffix, written directly after the digits: 10u8, 1.0f32.
        suffix = ""
        if k < n and line[k] in IDENT_START:
            m = k
            while m < n and line[m] in IDENT_CHARS:
                m += 1
            suffix = line[k:m]
            span = self.span(line_no, start, j, m)
            if suffix not in INT_SUFFIXES and suffix not in FLOAT_SUFFIXES:
                self.fail(
                    "E0105",
                    f"invalid suffix `{suffix}` on a number",
                    span,
                    "valid suffixes: i8 i16 i32 i64 u8 u16 u32 u64 f32 f64",
                )
            if suffix in INT_SUFFIXES and is_float:
                self.fail(
                    "E0105",
                    f"integer suffix `{suffix}` on a float literal",
                    span,
                    "a number with a fraction or exponent can only be f32 or f64",
                )
            if suffix in FLOAT_SUFFIXES and base != 10:
                self.fail(
                    "E0105",
                    f"float suffix `{suffix}` on a {BASE_NAMES[base]} literal",
                    span,
                    "float suffixes only follow decimal numbers",
                )
            k = m

        if is_float or suffix in FLOAT_SUFFIXES:
            kind = TokenKind.FLOAT
            value = float(value)
        else:
            kind = TokenKind.INT
        self.emit(kind, line[j:k], self.span(line_no, start, j, k), value, suffix)
        return k
