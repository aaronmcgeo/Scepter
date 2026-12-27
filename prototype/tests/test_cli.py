from pathlib import Path

import pytest
from scepter_proto.__main__ import main

EXAMPLES = Path(__file__).resolve().parents[2] / "examples"


def test_missing_file_is_a_usage_error(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["run", "no_such_file.scep"]) == 2
    assert "cannot read" in capsys.readouterr().err


def test_tokens_command_prints_tokens(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["tokens", str(EXAMPLES / "01_hello.scep")]) == 0
    out = capsys.readouterr().out
    assert "DEF" in out and "STRING" in out and "EOF" in out


def test_ast_command_prints_the_tree(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["ast", str(EXAMPLES / "01_hello.scep")]) == 0
    out = capsys.readouterr().out
    assert "FuncDef" in out and "Call" in out and "'Hello, Scepter!'" in out


def test_syntax_errors_exit_65_and_are_rendered(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    f = tmp_path / "bad.scep"
    f.write_text("x = 1\n", encoding="utf-8")
    assert main(["ast", str(f)]) == 65
    err = capsys.readouterr().err
    assert "error[E0208]" in err and "^" in err


def test_several_syntax_errors_are_all_shown(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    f = tmp_path / "bad.scep"
    f.write_text("def f():\n    1 = x\n    y = 2 +\n", encoding="utf-8")
    assert main(["ast", str(f)]) == 65
    err = capsys.readouterr().err
    assert err.count("error[") == 2


def test_the_old_file_extension_is_an_error(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    text = "import geo\n\n\ndef main():\n    print(geo.two())\n"
    (tmp_path / "a.sct").write_text(text)
    (tmp_path / "b.scep").write_text(text)
    (tmp_path / "geo.sct").write_text("def two() -> i64:\n    return 2\n")
    assert main(["check", str(tmp_path / "a.sct")]) == 65
    err = capsys.readouterr().err
    assert "error[E0309]" in err and "scepter migrate" in err
    assert main(["check", str(tmp_path / "b.scep")]) == 65
    err = capsys.readouterr().err
    assert "error[E0306]" in err and "geo.sct: `scepter migrate` renames it" in err
