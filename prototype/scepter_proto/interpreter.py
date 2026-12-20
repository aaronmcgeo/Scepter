"""Tree-walking interpreter. Aaron writes this."""

from __future__ import annotations

import sys
from typing import TextIO

from .ast import Module


def interpret(module: Module, out: TextIO = sys.stdout) -> None:
    """Run the program. `print` writes to `out`.

    Raise RuntimeFailure(diagnostic) with an E05xx code for the first runtime error.
    """
    raise NotImplementedError("TODO(human)")
