from pathlib import Path

import pytest
from scepter_proto.__main__ import main

EXAMPLES = Path(__file__).resolve().parents[2] / "examples"


def test_missing_file_is_a_usage_error(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["run", "no_such_file.sct"]) == 2
    assert "cannot read" in capsys.readouterr().err


def test_tokens_command_prints_tokens(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["tokens", str(EXAMPLES / "01_hello.sct")]) == 0
    out = capsys.readouterr().out
    assert "DEF" in out and "STRING" in out and "EOF" in out


def test_ast_command_prints_the_tree(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["ast", str(EXAMPLES / "01_hello.sct")]) == 0
    out = capsys.readouterr().out
    assert "FuncDef" in out and "Call" in out and "'Hello, Scepter!'" in out


def test_syntax_errors_exit_65_and_are_rendered(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    f = tmp_path / "bad.sct"
    f.write_text("x = 1\n", encoding="utf-8")
    assert main(["ast", str(f)]) == 65
    err = capsys.readouterr().err
    assert "error[E0208]" in err and "^" in err


def test_several_syntax_errors_are_all_shown(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    f = tmp_path / "bad.sct"
    f.write_text("def f():\n    1 = x\n    y = 2 +\n", encoding="utf-8")
    assert main(["ast", str(f)]) == 65
    err = capsys.readouterr().err
    assert err.count("error[") == 2
