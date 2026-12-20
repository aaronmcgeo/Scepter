from scepter_proto.diagnostics import Diagnostic, render
from scepter_proto.source import Source

TEXT = 'count = 3\n    total = "ten" + count\n'


def make(src: Source, start: int, end: int, **kwargs: str) -> Diagnostic:
    return Diagnostic("E0201", "mismatched types", src.span(start, end), **kwargs)


def test_span_has_one_based_line_and_column() -> None:
    src = Source("a.sct", TEXT)
    start = TEXT.index('"ten"')
    span = src.span(start, start + 5)
    assert (span.line, span.col) == (2, 13)


def test_render_matches_the_documented_format() -> None:
    src = Source("examples/07_types.sct", TEXT)
    start = TEXT.index('"ten"')
    diag = make(src, start, start + 5, label="expected i64, found str", help="use a number")
    assert render(diag, src) == (
        "error[E0201]: mismatched types\n"
        " --> examples/07_types.sct:2:13\n"
        "  |\n"
        '2 |     total = "ten" + count\n'
        "  |             ^^^^^ expected i64, found str\n"
        "  |\n"
        "  = help: use a number"
    )


def test_render_without_label_or_help() -> None:
    src = Source("a.sct", TEXT)
    out = render(make(src, 0, 5), src)
    assert out.splitlines()[-1] == "  | ^^^^^"
    assert "help" not in out


def test_zero_length_span_still_gets_one_caret() -> None:
    src = Source("a.sct", TEXT)
    assert render(make(src, 0, 0), src).splitlines()[-1] == "  | ^"


def test_underline_stops_at_the_end_of_the_first_line() -> None:
    src = Source("a.sct", TEXT)
    out = render(make(src, 0, len(TEXT)), src)
    assert out.splitlines()[-1] == "  | " + "^" * len("count = 3")


def test_gutter_widens_for_two_digit_line_numbers() -> None:
    text = "\n" * 9 + "x = 1\n"
    src = Source("a.sct", text)
    lines = render(make(src, 9, 14), src).splitlines()
    assert lines[1] == "  --> a.sct:10:1"
    assert lines[3] == "10 | x = 1"
