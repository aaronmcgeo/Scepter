"""Keeps a laptop awake during tests and measurements of hours. Standard library only."""

from __future__ import annotations

import os
import threading
import time

LOW = 30  # percent of the battery
_threads: list[threading.Thread] = []


def allowed(mains: int, percent: int) -> bool:
    """On mains power always, on battery only while there is enough of it. 255: not known."""
    return mains != 0 or LOW <= percent <= 100


def stay_awake() -> None:
    """On many laptops everything stands still soon after the screen has turned itself off (Windows
    calls that modern standby), also in the middle of a test. This keeps the screen on for as long
    as the program runs; no setting is changed. A battery that gets low is not used up for it: then
    the laptop may sleep, and the program goes on when it is awake again."""
    if os.name != "nt" or _threads:
        return
    import ctypes

    kernel = ctypes.windll.kernel32

    def hold() -> None:  # Windows forgets the wish when the thread that said it ends
        while True:
            status = (ctypes.c_ubyte * 12)()  # [0] mains or battery, [2] percent
            kernel.GetSystemPowerStatus(ctypes.byref(status))
            kernel.SetThreadExecutionState(
                0x80000003 if allowed(status[0], status[2]) else 0x80000000
            )
            time.sleep(30)

    _threads.append(threading.Thread(target=hold, daemon=True))
    _threads[0].start()
