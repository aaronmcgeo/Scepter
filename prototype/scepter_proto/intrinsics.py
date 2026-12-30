"""The intrinsics of the standard library (stdlib/intrinsics.txt), for the prototype.

Each one must behave exactly like its C version (`sct_i_<name>` in runtime/scepter_rt.c), because
the prototype is the reference the compiler is tested against. So math domain errors return NaN or
infinity (as C's libm does) instead of raising, case conversion is ASCII only, and string offsets
are UTF-8 byte offsets.
"""

from __future__ import annotations

import math
import os
import platform
import sys
import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

from .types import PRIMITIVES, Type

TABLE = Path(__file__).resolve().parents[2] / "stdlib" / "intrinsics.txt"

# Program arguments after `--` (set by __main__), and the state of stdin and the last file error.
PROGRAM_ARGS: list[str] = []
_state: dict[str, Any] = {"eof": False, "io_error": ""}


def load_table() -> dict[str, tuple[list[Type], Type]]:
    """name -> (parameter types, result type), parsed from stdlib/intrinsics.txt."""
    table: dict[str, tuple[list[Type], Type]] = {}
    for raw in TABLE.read_text(encoding="utf-8").splitlines():
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        head, ret = (part.strip() for part in line.split("->"))
        name, params = head.split("(", 1)
        if name.strip().startswith(("__py_", "__with_", "__draw_", "__test_")):
            continue  # they are newer than the prototype
        names = [p.strip() for p in params.rstrip(")").split(",") if p.strip()]
        table[name.strip()] = ([PRIMITIVES[p] for p in names], PRIMITIVES[ret])
    return table


SIGNATURES = load_table()


def _libm(fn: Callable[..., float]) -> Callable[..., float]:
    """C's libm returns NaN (or an infinity) where Python's math raises."""

    def call(*args: float) -> float:
        try:
            return fn(*args)
        except ValueError:
            if fn in (math.log, math.log10) and args[0] == 0.0:
                return -math.inf
            return math.nan
        except OverflowError:
            return math.inf

    return call


def _utf8(s: str) -> bytes:
    return s.encode("utf-8", "surrogatepass")


def _text(b: bytes) -> str:
    return b.decode("utf-8", "surrogatepass")


def _ascii_case(s: str, upper: bool) -> str:
    lo, hi, shift = ("a", "z", -32) if upper else ("A", "Z", 32)
    return "".join(chr(ord(c) + shift) if lo <= c <= hi else c for c in s)


def _read_line() -> str:
    line = sys.stdin.readline()
    if line == "":
        _state["eof"] = True
        return ""
    if line.endswith("\n"):
        line = line[:-1]
        if line.endswith("\r"):
            line = line[:-1]
    return line


def _io(fn: Callable[[], Any], default: Any) -> Any:
    try:
        value = fn()
    except OSError as err:
        _state["io_error"] = err.strerror or "input/output error"
        return default
    _state["io_error"] = ""
    return value


def _file_write(path: str, text: str, append: bool) -> bool:
    def write() -> bool:
        with open(path, "ab" if append else "wb") as f:
            f.write(_utf8(text))
        return True

    return _io(write, False)


_files: dict[int, Any] = {}


def _handle_open(path: str, mode: str) -> int:
    if mode not in ("r", "w", "a"):
        _state["io_error"] = 'a file is opened with "r", "w" or "a"'
        return 0

    def opened() -> int:
        handle = len(_files) + 1
        _files[handle] = open(path, mode + "b")  # noqa: SIM115
        return handle

    return _io(opened, 0)


def _handle(f: Callable[[Any], Any], handle: int, default: Any) -> Any:
    file = _files.get(handle)
    if file is None or file.closed:
        _state["io_error"] = "the file is closed"
        return default
    return _io(lambda: f(file), default)


def _put(file: Any, text: str) -> bool:
    file.write(_utf8(text))
    return True


def _close(file: Any) -> bool:
    file.close()
    return True


def _file_remove(path: str) -> bool:
    def remove() -> bool:
        os.remove(path)
        return True

    return _io(remove, False)


def _str_find(s: str, sub: str, start: int) -> int:
    b = _utf8(s)
    if start < 0 or start > len(b):
        return -1
    return b.find(_utf8(sub), start)


def _str_slice(s: str, a: int, b: int) -> str:
    raw = _utf8(s)
    a, b = max(0, min(a, len(raw))), max(0, min(b, len(raw)))
    return _text(raw[a:b]) if a < b else ""


def _str_byte(s: str, i: int) -> int:
    raw = _utf8(s)
    return raw[i] if 0 <= i < len(raw) else -1


def _eprint(text: str) -> None:
    sys.stdout.flush()
    sys.stderr.write(text + "\n")
    sys.stderr.flush()


def _write(text: str) -> None:
    sys.stdout.write(text)
    sys.stdout.flush()


def _fmt_fixed(x: float, digits: int) -> str:
    if math.isnan(x):
        return "nan"
    if math.isinf(x):
        return "inf" if x > 0 else "-inf"
    return f"{x:.{max(0, min(digits, 40))}f}"


def _exit(code: int) -> None:
    sys.stdout.flush()
    raise SystemExit(code)


def _str_char(n: int) -> str:
    return chr(n) if 0 <= n < 0xD800 or 0xDFFF < n < 0x110000 else "\ufffd"


IMPLEMENTATIONS: dict[str, Callable[..., Any]] = {
    "__sin": _libm(math.sin),
    "__cos": _libm(math.cos),
    "__tan": _libm(math.tan),
    "__asin": _libm(math.asin),
    "__acos": _libm(math.acos),
    "__atan": _libm(math.atan),
    "__atan2": _libm(math.atan2),
    "__exp": _libm(math.exp),
    "__log": _libm(math.log),
    "__log10": _libm(math.log10),
    "__floor": lambda x: float(math.floor(x)) if math.isfinite(x) else x,
    "__ceil": lambda x: float(math.ceil(x)) if math.isfinite(x) else x,
    "__clock_ns": time.monotonic_ns,
    "__sleep_ms": lambda ms: time.sleep(max(0, ms) / 1000) and None,
    "__today": lambda: int(time.strftime("%Y%m%d")),
    "__set_threads": lambda n: None,
    "__peak_memory": lambda: 0,
    "__free_memory": lambda: 0,
    "__cores": lambda: os.cpu_count() or 1,
    "__topology": lambda: f"{os.cpu_count() or 1} {os.cpu_count() or 1}\n",
    "__own_cores": lambda on: None,
    "__processor": lambda: platform.processor() or "unknown",
    "__kernels": lambda: "",
    "__tune": lambda again: "",
    "__setting": lambda name: 0.0,
    "__arg_count": lambda: len(PROGRAM_ARGS),
    "__arg": lambda i: PROGRAM_ARGS[i] if 0 <= i < len(PROGRAM_ARGS) else "",
    "__env_has": lambda name: name in os.environ,
    "__env_get": lambda name: os.environ.get(name, ""),
    "__read_line": _read_line,
    "__stdin_eof": lambda: _state["eof"],
    "__eprint": _eprint,
    "__write": _write,
    "__file_read": lambda path: _io(lambda: _text(Path(path).read_bytes()), ""),
    "__file_write": _file_write,
    "__file_exists": lambda path: os.path.isfile(path),
    "__file_remove": _file_remove,
    "__handle_open": _handle_open,
    "__handle_line": lambda h: _handle(lambda f: _text(f.readline()), h, ""),
    "__handle_put": lambda h, text: _handle(lambda f: _put(f, text), h, False),
    "__handle_close": lambda h: h == 0 or _handle(_close, h, False),
    "__io_error": lambda: _state["io_error"],
    "__str_byte_len": lambda s: len(_utf8(s)),
    "__str_byte": _str_byte,
    "__str_find": _str_find,
    "__str_slice": _str_slice,
    "__str_upper": lambda s: _ascii_case(s, True),
    "__str_lower": lambda s: _ascii_case(s, False),
    "__str_char": _str_char,
    "__exit": _exit,
    "__fmt_fixed": _fmt_fixed,
    "__str_to_f64": float,
}

assert set(IMPLEMENTATIONS) == set(SIGNATURES), "stdlib/intrinsics.txt and intrinsics.py differ"
