"""Things that are easier to write in Python, for the programs next to it."""

import pickle
import sys


class Last:
    """Calls a function when it is deleted.

    With `cycle` that is only when Python ends.
    """

    def __init__(self, f, cycle=False):
        self.f = f
        self.me = self if cycle else None

    def __del__(self):
        self.f(1)


class Loud:
    """Calls a function when it is turned into text."""

    def __init__(self, f):
        self.f = f

    def __str__(self):
        self.f(1)
        return "loud"


class Told:
    """Says when it is entered and left."""

    def __init__(self, name):
        self.name = name

    def __enter__(self):
        print("in", self.name)
        return self

    def __exit__(self, kind, value, trace):
        print("out", self.name)


class Silent:
    def __str__(self):
        raise ValueError("no text")


saved = {}


class Broken:
    """Nothing works with it."""

    def __str__(self):
        raise ValueError("no text")

    def __enter__(self):
        raise RuntimeError("no way in")

    def __exit__(self, kind, value, trace):
        print("wrong")


def twice(f, x):
    """Calls it two times. What goes wrong the first time does not matter."""
    try:
        f(x)
    except ValueError as e:
        print("python:", e)
    return f(x)


def free_to_go() -> bool:
    """May this thread run on every core that the program may use?"""
    if sys.platform != "win32":
        return True
    import ctypes

    k = ctypes.WinDLL("kernel32")
    word = ctypes.c_size_t
    k.GetCurrentProcess.restype = k.GetCurrentThread.restype = ctypes.c_void_p
    k.GetProcessAffinityMask.argtypes = [
        ctypes.c_void_p,
        ctypes.POINTER(word),
        ctypes.POINTER(word),
    ]
    k.SetThreadAffinityMask.argtypes, k.SetThreadAffinityMask.restype = (
        [ctypes.c_void_p, word],
        word,
    )
    mine, all_ = word(), word()
    k.GetProcessAffinityMask(k.GetCurrentProcess(), ctypes.byref(mine), ctypes.byref(all_))
    before = k.SetThreadAffinityMask(k.GetCurrentThread(), mine.value)
    k.SetThreadAffinityMask(k.GetCurrentThread(), before)
    return before == mine.value


def can_be_tied(threads: int, slow_cores: bool) -> bool:
    """Should the main thread have a core of its own now? Only one program at a time does that."""
    import os

    if sys.platform != "win32" or os.environ.get("SCEPTER_PIN") == "off" or not slow_cores:
        return False
    return threads <= 4 and (not free_to_go() or not _others_do_it())


def _others_do_it() -> bool:
    import ctypes

    k = ctypes.WinDLL("kernel32")
    k.OpenMutexW.restype = ctypes.c_void_p
    k.CloseHandle.argtypes = [ctypes.c_void_p]
    h = k.OpenMutexW(0x100000, False, "Scepter-own-cores")
    if h:
        k.CloseHandle(h)
    return bool(h)


def catches(f, *args):
    """Calls a function and catches what it raises."""
    try:
        f(*args)
        print("python: no exception")
    except Exception as e:
        print("python:", type(e).__name__, e)


KEPT: list[BaseException] = []


def keeps(f, *args):
    """Calls a function and keeps what it raises, for `raises_kept`."""
    try:
        f(*args)
    except Exception as e:
        KEPT.append(e)
        return pickle.loads(pickle.dumps(e)).args == e.args
    return False


def raises_kept():
    raise KEPT[-1]
