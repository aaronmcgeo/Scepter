"""Type representations used by the checker.

SKELETON. TODO(human): add the primitive, struct, enum, list and function types as DQ-14 to DQ-21
are decided.
"""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Type:
    name: str
