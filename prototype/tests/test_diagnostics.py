from scepter_proto.diagnostics import Diagnostic, render
from scepter_proto.source import Source

TEXT = 'count = 3\n    total = "ten" + count\n'


def make(src: Source, start: int, end: int, **kwargs: str) -> Diagnostic:
    return Diagnostic("E0201", "mismatched types", src.span(start, end), **kwargs)


def test_span_has_one_based_line_and_column() -> None:
    src = Source("a.scep", TEXT)
    start = TEXT.index('"ten"')
    span = src.span(start, start + 5)
    assert (span.line, span.col) == (2, 13)


def test_render_matches_the_documented_format() -> None:
    src = Source("examples/07_types.scep", TEXT)
    start = TEXT.index('"ten"')
    diag = make(src, start, start + 5, label="expected i64, found str", help="use a number")
    assert render(diag, src) == (
        "error[E0201]: mismatched types\n"
        " --> examples/07_types.scep:2:13\n"
        "  |\n"
        '2 |     total = "ten" + count\n'
        "  |             ^^^^^ expected i64, found str\n"
        "  |\n"
        "  = help: use a number"
    )


def test_render_without_label_or_help() -> None:
    src = Source("a.scep", TEXT)
    out = render(make(src, 0, 5), src)
    assert out.splitlines()[-1] == "  | ^^^^^"
    assert "help" not in out


def test_zero_length_span_still_gets_one_caret() -> None:
    src = Source("a.scep", TEXT)
    assert render(make(src, 0, 0), src).splitlines()[-1] == "  | ^"


def test_underline_stops_at_the_end_of_the_first_line() -> None:
    src = Source("a.scep", TEXT)
    out = render(make(src, 0, len(TEXT)), src)
    assert out.splitlines()[-1] == "  | " + "^" * len("count = 3")


def test_gutter_widens_for_two_digit_line_numbers() -> None:
    text = "\n" * 9 + "x = 1\n"
    src = Source("a.scep", text)
    lines = render(make(src, 9, 14), src).splitlines()
    assert lines[1] == "  --> a.scep:10:1"
    assert lines[3] == "10 | x = 1"


# ---- real error messages, end to end (the three favourites in docs/error-showcase.md) ----


def shown(example: str, capsys) -> str:
    """The text the compiler prints on stderr when checking an example file."""
    from pathlib import Path

    from scepter_proto.__main__ import main

    path = Path(__file__).resolve().parents[2] / "examples" / example
    assert main(["check", str(path)]) == 65
    # The first line of each message names the file; keep the test independent of where it is.
    return capsys.readouterr().err.replace(path.as_posix(), f"examples/{example}")


def test_type_mismatch_message(capsys):
    assert shown("16_error_types.scep", capsys) == (
        "error[E0401]: mismatched types\n"
        " --> examples/16_error_types.scep:8:21\n"
        "  |\n"
        '8 |     total = "ten" + count\n'
        "  |                     ^^^^^ expected str, found i64\n"
        "  |\n"
        "  = help: turn the value into text with `str(x)`\n\n"
    )


def test_undefined_name_message_suggests_the_close_name(capsys):
    assert shown("17_error_names.scep", capsys) == (
        "error[E0301]: cannot find `totl`\n"
        " --> examples/17_error_names.scep:8:11\n"
        "  |\n"
        "8 |     print(totl)\n"
        "  |           ^^^^ not defined in this scope\n"
        "  |\n"
        "  = help: did you mean `total`?\n\n"
    )


def test_non_exhaustive_match_message_names_the_missing_case(capsys):
    assert shown("18_error_match.scep", capsys) == (
        "error[E0405]: non-exhaustive match\n"
        "  --> examples/18_error_match.scep:13:11\n"
        "   |\n"
        "13 |     match c:\n"
        "   |           ^ missing: Blue\n"
        "   |\n"
        "   = help: add `case Blue:`, or a `case _:`\n\n"
    )


def test_several_errors_end_with_a_count(tmp_path, capsys):
    from scepter_proto.__main__ import main

    f = tmp_path / "two.scep"
    f.write_text("def main():\n    a = nope1\n    b = nope2\n", encoding="utf-8")
    assert main(["check", str(f)]) == 65
    err = capsys.readouterr().err
    assert err.count("error[E0301]") == 2
    assert err.rstrip().endswith("because of 2 errors")
