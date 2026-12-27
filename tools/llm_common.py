"""What the tests of language models share (tools/llm_test.py, tools/llm_tokens.py)."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MODELS = Path(os.environ.get("SCEPTER_MODELS", ROOT.parent / "scepter-models"))
# Tests and races use the settings that everybody starts with, and leave the file of the user
# alone (docs/tuning.md).
os.environ.setdefault("SCEPTER_TUNE", "off")
EXE = ".exe" if os.name == "nt" else ""
failed: list[str] = []


def check(ok: bool, what: str) -> None:
    if not ok:
        failed.append(what)
        print(f"FAIL  {what}")


def build(name: str, release: bool, folder: str = "tests/llm") -> Path:
    out = ROOT / "target" / "scepter" / "llm" / f"{name}{EXE}"
    out.parent.mkdir(parents=True, exist_ok=True)
    compiler = ROOT / "target" / "debug" / f"scepter{EXE}"
    cmd = [str(compiler), "build", f"{folder}/{name}.scep", "-o", str(out)]
    subprocess.run([*cmd, *(["--release"] if release else [])], cwd=ROOT, check=True)
    return out


def run(exe: Path, *args: object, timeout: float = 600, typed: str = "") -> str:
    """What it prints. `typed`: what somebody types."""
    cmd = [*os.environ.get("SCEPTER_RUN_WITH", "").split(), str(exe), *map(str, args)]
    r = subprocess.run(cmd, input=typed.encode(), capture_output=True, timeout=timeout, cwd=ROOT)
    out = r.stdout.decode("utf-8", "replace") + r.stderr.decode("utf-8", "replace")
    if r.returncode != 0:
        raise RuntimeError(f"exit code {r.returncode}: {out[-500:]}")
    return out
