from pathlib import Path

import pytest
from scepter_proto.__main__ import main


def test_missing_file_is_a_usage_error(capsys: pytest.CaptureFixture[str]) -> None:
    assert main(["run", "no_such_file.sct"]) == 2
    assert "cannot read" in capsys.readouterr().err


def test_unwritten_stage_exits_1_with_a_note(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    # Remove this test once the lexer exists: it only guards the "not written yet" path.
    f = tmp_path / "a.sct"
    f.write_text("x\n", encoding="utf-8")
    assert main(["tokens", str(f)]) == 1
    assert "TODO(human)" in capsys.readouterr().err
