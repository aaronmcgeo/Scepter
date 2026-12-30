"""Writes bench/phase6/kaggle-phase6.ipynb: matmul_cause.py, and what a machine of Kaggle needs to run it.

Usage: python bench/phase6/make_notebook.py [--check]      (--check: is the notebook up to date?)
"""

# ruff: noqa: E501

from __future__ import annotations

import ast
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NOTEBOOK = HERE / "kaggle-phase6.ipynb"
VERSION = "v0.5.0"

INTRO = """# Why is a product of matrices slower than PyTorch's here?

On a Xeon at Kaggle, [Scepter](https://github.com/aaronmcgeo/Scepter) was 5 to 20% slower than PyTorch at single products of
matrices (`bench/phase5/kaggle-2bf6ea4.md`). This notebook looks for the reason: threads, sizes of blocks, sizes of tasks, and what
PyTorch does differently.

1. **Settings → Internet → On**, and **Accelerator → None**.
2. **Save Version → Save & Run All (Commit)**. It then runs without the browser. It takes about half an hour.
3. Download `matmul-cause.md` from the tab **Output** of the saved version. The last cell also prints it.
"""

SETUP = f"""# ruff: noqa
import os, subprocess, sys
from pathlib import Path

HOME = Path("/kaggle/working") if Path("/kaggle/working").is_dir() else Path.cwd()
WORK = Path("/tmp/scepter-m8")
WORK.mkdir(exist_ok=True)
os.environ["PATH"] = f"{{Path.home()}}/.cargo/bin:/usr/local/bin:" + os.environ["PATH"]
os.environ["SCEPTER_CC"] = "clang"
sudo = "" if os.geteuid() == 0 else "sudo "


def step(name, command, minutes=20):
    print("=====", name, flush=True)
    done = subprocess.run(["bash", "-c", "set -eo pipefail; " + command], cwd=WORK, text=True, errors="replace",
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=minutes * 60)
    print(done.stdout[-1500:], flush=True)
    if done.returncode != 0:
        raise SystemExit(f"{{name}} failed with exit code {{done.returncode}}")


step("clang", f"{{sudo}}apt-get update -qq; {{sudo}}apt-get install -y -qq build-essential wget git lsb-release software-properties-common gnupg "
     f"&& wget -q https://apt.llvm.org/llvm.sh && {{sudo}}bash llvm.sh 18 && {{sudo}}ln -sf /usr/bin/clang-18 /usr/local/bin/clang "
     f"&& {{sudo}}ln -sf /usr/bin/ld.lld-18 /usr/local/bin/ld.lld && clang --version | head -1")
step("Rust", "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal && cargo --version")
step("Scepter", "rm -rf Scepter && git clone -q --depth 1 -b {VERSION} https://github.com/aaronmcgeo/Scepter.git && cd Scepter "
     "&& git log -1 --format='%h %s' && cargo build -q -p scepter-driver && target/debug/scepter --version")
"""

RUN = """import shutil
p = subprocess.Popen([sys.executable, str(HOME / "matmul_cause.py"), "--scepter", str(WORK / "Scepter/target/debug/scepter"),
                      "--out", str(WORK / "matmul-cause.md")], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
said = []
for line in p.stdout:
    print(line, end="", flush=True)
    said.append(line)
code = p.wait()
# Also half of the results is worth something.
(HOME / "matmul-cause.md").write_text("".join(said))
print("\\nexit code", code, "- the results are in", HOME / "matmul-cause.md")
"""


def cell(kind: str, text: str) -> dict[str, object]:
    out: dict[str, object] = {"cell_type": kind, "metadata": {}, "source": text.splitlines(True)}
    if kind == "code":
        out |= {"execution_count": None, "outputs": []}
    return out


def notebook() -> str:
    script = (HERE / "matmul_cause.py").read_text(encoding="utf-8")
    cells = [
        cell("markdown", INTRO),
        cell("code", SETUP),
        cell("markdown", "The program that measures (`bench/phase6/matmul_cause.py`):"),
        # `%%writefile` takes a path as it stands, so this cell writes the file itself.
        cell(
            "code",
            f"SCRIPT = {json.dumps(script)}\n(HOME / 'matmul_cause.py').write_text(SCRIPT)\n",
        ),
        cell("code", RUN),
    ]
    kernel = {"display_name": "Python 3", "language": "python", "name": "python3"}
    meta = {"kernelspec": kernel, "language_info": {"name": "python"}}
    whole = {"cells": cells, "metadata": meta, "nbformat": 4, "nbformat_minor": 4}
    return json.dumps(whole, indent=1, ensure_ascii=False) + "\n"


def meaning(text: str) -> list[str]:
    """The cells without how they are laid out: ruff formats notebooks too."""
    cells = [(c["cell_type"], "".join(c["source"])) for c in json.loads(text)["cells"]]
    return [ast.dump(ast.parse(t)) if kind == "code" else t.strip() for kind, t in cells]


if __name__ == "__main__":
    if "--check" in sys.argv:
        same = meaning(NOTEBOOK.read_text(encoding="utf-8")) == meaning(notebook())
        sys.exit(0 if same else "kaggle-phase6.ipynb is old: python bench/phase6/make_notebook.py")
    NOTEBOOK.write_text(notebook(), encoding="utf-8", newline="\n")
    print(NOTEBOOK)
