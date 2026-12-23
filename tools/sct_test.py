"""The old name of scep_test.py, until v0.6."""

import runpy
from pathlib import Path

runpy.run_path(str(Path(__file__).with_name("scep_test.py")), run_name="__main__")
