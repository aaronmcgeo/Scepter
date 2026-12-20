"""The spec for the indent lexer. Read the source strings carefully: the spaces matter."""

import pytest
from indent_lexer import IndentError, Token, lex


def kinds(tokens: list[Token]) -> list[str]:
    return [t.kind for t in tokens]


def test_empty_source_gives_only_eof():
    assert lex("") == [Token("EOF", "", 1)]


def test_flat_code_gives_only_lines_and_newlines_then_eof():
    tokens = lex("a = 1\nb = 2\n")
    assert kinds(tokens) == ["LINE", "NEWLINE", "LINE", "NEWLINE", "EOF"]
    assert [t.value for t in tokens if t.kind == "LINE"] == ["a = 1", "b = 2"]


def test_nested_block_gives_indent_before_and_dedent_after():
    src = "if x:\n    y\nz\n"
    assert kinds(lex(src)) == [
        "LINE", "NEWLINE",
        "INDENT", "LINE", "NEWLINE",
        "DEDENT", "LINE", "NEWLINE",
        "EOF",
    ]  # fmt: skip


def test_closing_two_levels_at_once_gives_two_dedents_in_a_row():
    src = "a:\n    b:\n        c\nd\n"
    assert kinds(lex(src)) == [
        "LINE", "NEWLINE",
        "INDENT", "LINE", "NEWLINE",
        "INDENT", "LINE", "NEWLINE",
        "DEDENT", "DEDENT", "LINE", "NEWLINE",
        "EOF",
    ]  # fmt: skip


def test_blank_and_whitespace_only_lines_produce_nothing_and_keep_the_level():
    # The empty line and the 8-space line inside the block must not close or open anything.
    src = "if x:\n    y\n\n        \n    z\n"
    assert kinds(lex(src)) == [
        "LINE", "NEWLINE",
        "INDENT", "LINE", "NEWLINE",
        "LINE", "NEWLINE",
        "DEDENT", "EOF",
    ]  # fmt: skip


def test_comment_only_lines_are_ignored():
    src = "a\n# a comment\n        # an indented comment\nb\n"
    tokens = lex(src)
    assert kinds(tokens) == ["LINE", "NEWLINE", "LINE", "NEWLINE", "EOF"]
    assert [t.value for t in tokens if t.kind == "LINE"] == ["a", "b"]


def test_end_of_file_closes_every_open_level():
    src = "a:\n    b:\n        c\n"
    assert kinds(lex(src))[-3:] == ["DEDENT", "DEDENT", "EOF"]


def test_last_line_without_a_trailing_newline_still_works():
    assert kinds(lex("a:\n    b")) == [
        "LINE", "NEWLINE",
        "INDENT", "LINE", "NEWLINE",
        "DEDENT", "EOF",
    ]  # fmt: skip


def test_dedent_to_a_level_never_opened_raises_with_its_line():
    # Levels open: 0 and 8. Line 3 dedents to 4, which was never opened.
    src = "a:\n        b\n    c\n"
    with pytest.raises(IndentError) as err:
        lex(src)
    assert err.value.line == 3


def test_tab_in_indentation_raises_with_its_line():
    # Scepter allows spaces only (docs/decisions.md, 2026-12-20).
    src = "a:\n\tb\n"
    with pytest.raises(IndentError) as err:
        lex(src)
    assert err.value.line == 2


def test_every_token_has_the_right_line_number():
    src = "a:\n    b\n\nc\n"
    assert lex(src) == [
        Token("LINE", "a:", 1),
        Token("NEWLINE", "", 1),
        Token("INDENT", "", 2),
        Token("LINE", "b", 2),
        Token("NEWLINE", "", 2),
        Token("DEDENT", "", 4),  # line 3 is blank, so line 4 closes the block
        Token("LINE", "c", 4),
        Token("NEWLINE", "", 4),
        Token("EOF", "", 5),  # 4 lines, so EOF is line 5
    ]


FIB = """\
def fib(n: int) -> int:
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

print(fib(10))
"""


def test_fib_example_gives_the_exact_token_sequence():
    assert lex(FIB) == [
        Token("LINE", "def fib(n: int) -> int:", 1),
        Token("NEWLINE", "", 1),
        Token("INDENT", "", 2),
        Token("LINE", "if n < 2:", 2),
        Token("NEWLINE", "", 2),
        Token("INDENT", "", 3),
        Token("LINE", "return n", 3),
        Token("NEWLINE", "", 3),
        Token("DEDENT", "", 4),
        Token("LINE", "return fib(n - 1) + fib(n - 2)", 4),
        Token("NEWLINE", "", 4),
        Token("DEDENT", "", 6),
        Token("LINE", "print(fib(10))", 6),
        Token("NEWLINE", "", 6),
        Token("EOF", "", 7),
    ]
