"""Lexer tests (milestone M1). They only use syntax decided in Batch A (DQ-01 to DQ-06)."""

import pytest
from scepter_proto.diagnostics import CompileError
from scepter_proto.lexer import lex
from scepter_proto.source import Source
from scepter_proto.tokens import Token, TokenKind

K = TokenKind


def tokens(text: str) -> list[Token]:
    return lex(Source("t.scep", text))


def kinds(text: str) -> list[TokenKind]:
    return [t.kind for t in tokens(text)]


def error_code(text: str) -> str:
    with pytest.raises(CompileError) as err:
        tokens(text)
    return err.value.diagnostics[0].code


# ---- names, keywords, reserved words (DQ-06) ----


def test_empty_source_is_only_eof():
    assert kinds("") == [K.EOF]


def test_names_and_keywords():
    assert kinds("def foo_1 True None\n") == [K.DEF, K.NAME, K.TRUE, K.NONE, K.NEWLINE, K.EOF]


def test_keywords_are_case_sensitive():
    assert kinds("true\n")[0] == K.NAME  # only True is the keyword


def test_reserved_word_cannot_be_used():
    assert error_code("class = 1\n") == "E0108"
    assert error_code("as = 1\n") == "E0108"


def test_unexpected_character():
    assert error_code("x = $\n") == "E0106"
    assert error_code("x = é\n") == "E0106"  # identifiers are ASCII only


# ---- numbers (DQ-03) ----


@pytest.mark.parametrize(
    ("text", "kind", "value", "suffix"),
    [
        ("42", K.INT, 42, ""),
        ("1_000_000", K.INT, 1_000_000, ""),
        ("0xFF", K.INT, 255, ""),
        ("0b1010", K.INT, 10, ""),
        ("0o17", K.INT, 15, ""),
        ("0xDEAD_BEEF", K.INT, 0xDEADBEEF, ""),
        ("3.14", K.FLOAT, 3.14, ""),
        ("1e-3", K.FLOAT, 0.001, ""),
        ("2.5e3", K.FLOAT, 2500.0, ""),
        ("10u8", K.INT, 10, "u8"),
        ("0xFFu8", K.INT, 255, "u8"),
        ("5i64", K.INT, 5, "i64"),
        ("1.0f32", K.FLOAT, 1.0, "f32"),
        ("1e-3f64", K.FLOAT, 0.001, "f64"),
        ("2f32", K.FLOAT, 2.0, "f32"),  # an integer written with a float suffix is a float
    ],
)
def test_number_literals(text, kind, value, suffix):
    tok = tokens(text + "\n")[0]
    assert (tok.kind, tok.value, tok.suffix, tok.text) == (kind, value, suffix, text)


@pytest.mark.parametrize(
    "text",
    ["1_", "1__0", "0x", "0b102", "0xFFFF_", "1.5u8", "10u9", "0b1f32", "12abc", "1e5i32"],
)
def test_bad_number_literals(text):
    assert error_code(text + "\n") == "E0105"


def test_a_dot_without_digits_is_not_part_of_the_number():
    # `1.` is the number 1 followed by a DOT (field access syntax), not a float.
    assert kinds("1.x\n")[:3] == [K.INT, K.DOT, K.NAME]


# ---- strings (DQ-04) ----


def test_string_with_escapes():
    tok = tokens(r'"a\tb\n\"q\"\\\0"' + "\n")[0]
    assert tok.kind == K.STRING and tok.value == 'a\tb\n"q"\\\0'


def test_raw_string_keeps_backslashes():
    tok = tokens(r'r"C:\data\x.bin"' + "\n")[0]
    assert tok.value == r"C:\data\x.bin"


def test_a_name_ending_in_r_is_not_a_raw_string_prefix():
    assert kinds('bar "x"\n')[:2] == [K.NAME, K.STRING]


def test_unterminated_string():
    assert error_code('"abc\n') == "E0103"


def test_unknown_escape():
    assert error_code('"a\\qb"\n') == "E0104"


def test_hash_inside_a_string_is_text():
    toks = tokens('"item #3"  # real comment\n')
    assert [t.kind for t in toks] == [K.STRING, K.NEWLINE, K.EOF]
    assert toks[0].value == "item #3"


# ---- operators ----


def test_longest_operator_wins():
    ops = "** **= // //= |> -> == != <= >= << >> += -= *= /= %="
    got = kinds(ops + "\n")[:-2]
    assert got == [
        K.STARSTAR,
        K.STARSTAREQ,
        K.SLASHSLASH,
        K.SLASHSLASHEQ,
        K.PIPEGT,
        K.ARROW,
        K.EQEQ,
        K.NOTEQ,
        K.LE,
        K.GE,
        K.LSHIFT,
        K.RSHIFT,
        K.PLUSEQ,
        K.MINUSEQ,
        K.STAREQ,
        K.SLASHEQ,
        K.PERCENTEQ,
    ]


def test_lone_bang_is_an_error():
    assert error_code("!x\n") == "E0106"


# ---- comments (DQ-02) ----


def test_comment_only_and_blank_lines_produce_nothing():
    assert kinds("# hi\n\n   \n  # indented\nx\n") == [K.NAME, K.NEWLINE, K.EOF]


def test_trailing_comment_is_dropped():
    assert kinds("x = 1  # note\n") == [K.NAME, K.ASSIGN, K.INT, K.NEWLINE, K.EOF]


def test_double_hash_is_an_ordinary_comment():
    assert kinds("## not a doc comment\nx\n") == [K.NAME, K.NEWLINE, K.EOF]


# ---- indentation (DQ-01) ----


def test_block_gives_indent_and_dedent():
    assert kinds("if x:\n    y\nz\n") == [
        K.IF, K.NAME, K.COLON, K.NEWLINE,
        K.INDENT, K.NAME, K.NEWLINE,
        K.DEDENT, K.NAME, K.NEWLINE,
        K.EOF,
    ]  # fmt: skip


@pytest.mark.parametrize("width", [1, 2, 3, 4, 8])
def test_any_consistent_width_is_fine(width):
    pad = " " * width
    src = f"if a:\n{pad}if b:\n{pad}{pad}c\nd\n"
    ks = kinds(src)
    assert ks.count(K.INDENT) == 2 and ks.count(K.DEDENT) == 2


def test_closing_two_blocks_gives_two_dedents():
    ks = kinds("a:\n    b:\n        c\nd\n")
    i = ks.index(K.DEDENT)
    assert ks[i : i + 3] == [K.DEDENT, K.DEDENT, K.NAME]


def test_end_of_file_closes_open_blocks():
    assert kinds("a:\n    b:\n        c\n")[-3:] == [K.DEDENT, K.DEDENT, K.EOF]


def test_last_line_without_newline_still_gets_a_newline_token():
    assert kinds("a:\n    b")[-4:] == [K.NAME, K.NEWLINE, K.DEDENT, K.EOF]


def test_blank_and_comment_lines_do_not_change_the_level():
    ks = kinds("if x:\n    y\n\n        \n  # odd comment\n    z\n")
    assert ks.count(K.INDENT) == 1 and ks.count(K.DEDENT) == 1


def test_tab_in_indentation():
    assert error_code("a:\n\tb\n") == "E0101"


def test_dedent_to_a_level_never_opened():
    assert error_code("a:\n        b\n    c\n") == "E0102"


def test_crlf_line_endings():
    assert kinds("a:\r\n    b\r\n") == [
        K.NAME, K.COLON, K.NEWLINE, K.INDENT, K.NAME, K.NEWLINE, K.DEDENT, K.EOF,
    ]  # fmt: skip


# ---- line continuation inside brackets (DQ-05) ----


def test_no_newline_or_indent_inside_brackets():
    src = "f(\n    1,\n        2,   # comment\n)\nx\n"
    ks = kinds(src)
    assert K.INDENT not in ks
    assert ks == [
        K.NAME, K.LPAREN, K.INT, K.COMMA, K.INT, K.COMMA, K.RPAREN, K.NEWLINE,
        K.NAME, K.NEWLINE, K.EOF,
    ]  # fmt: skip


def test_unclosed_bracket():
    assert error_code("f(1,\n") == "E0107"


def test_unmatched_and_mismatched_brackets():
    assert error_code("x)\n") == "E0107"
    assert error_code("(1]\n") == "E0107"


def test_backslash_is_not_a_continuation():
    assert error_code("x = 1 + \\\n  2\n") == "E0106"


# ---- spans ----


def test_spans_have_line_and_column():
    toks = tokens("x = 12\n  # c\ny\n")
    x, eq, num = toks[0], toks[1], toks[2]
    assert (x.span.line, x.span.col) == (1, 1)
    assert (eq.span.line, eq.span.col) == (1, 3)
    assert (num.span.line, num.span.col, num.span.end - num.span.start) == (1, 5, 2)
    y = next(t for t in toks if t.text == "y")
    assert (y.span.line, y.span.col) == (3, 1)


def test_error_reports_the_right_position():
    with pytest.raises(CompileError) as err:
        tokens("a = 1\nb = $\n")
    span = err.value.diagnostics[0].span
    assert (span.line, span.col) == (2, 5)
