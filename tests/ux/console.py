"""For tools/ux_test.py, on Windows: does things with a console and says as JSON what happened.

    python tests/ux/console.py screen|wait|input|stop PROGRAM

It has to be started with a console of its own (CREATE_NO_WINDOW: one that nobody sees).
"""

from __future__ import annotations

import ctypes
import json
import os
import subprocess
import sys
import time
from ctypes import wintypes

k = ctypes.WinDLL("kernel32", use_last_error=True)
k.CreateFileW.restype = wintypes.HANDLE
OLD_PAGE = 850


class Key(ctypes.Structure):
    _fields_ = [
        ("kind", wintypes.WORD),
        ("down", wintypes.BOOL),
        ("times", wintypes.WORD),
        ("key", wintypes.WORD),
        ("scan", wintypes.WORD),
        ("char", wintypes.WCHAR),
        ("state", wintypes.DWORD),
    ]


class Info(ctypes.Structure):
    _fields_ = [
        ("size", wintypes._COORD),
        ("cursor", wintypes._COORD),
        ("rest", ctypes.c_byte * 16),
    ]


def end_together() -> None:
    """When this program ends, however that happens, Windows ends those that it has started."""
    k.CreateJobObjectW.restype = k.GetCurrentProcess.restype = wintypes.HANDLE
    job = wintypes.HANDLE(k.CreateJobObjectW(None, None))
    # JOBOBJECT_EXTENDED_LIMIT_INFORMATION on 64 bits: the flags are at 16. Nobody closes the
    # handle before the end.
    limits = bytearray(144)
    limits[16:20] = (0x2000).to_bytes(4, "little")  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    buffer = (ctypes.c_char * 144).from_buffer(limits)
    good = k.SetInformationJobObject(job, 9, buffer, 144)
    if not good or not k.AssignProcessToJobObject(job, wintypes.HANDLE(k.GetCurrentProcess())):
        raise ctypes.WinError(ctypes.get_last_error())


def console(name: str) -> wintypes.HANDLE:
    # Reading and writing, for everybody, one that is there
    return wintypes.HANDLE(k.CreateFileW(name, 0xC0000000, 3, None, 3, 0, None))


def screen() -> str:
    h, info = console("CONOUT$"), Info()
    k.GetConsoleScreenBufferInfo(h, ctypes.byref(info))
    width = info.size.X
    count = width * 40
    text, n = ctypes.create_unicode_buffer(count + 1), wintypes.DWORD()
    k.ReadConsoleOutputCharacterW(h, text, count, wintypes._COORD(0, 0), ctypes.byref(n))
    k.CloseHandle(h)
    lines = [text[i : i + width].rstrip() for i in range(0, count, width)]
    return "\n".join(lines).rstrip()


def type_keys(text: str) -> None:
    h, units = console("CONIN$"), text.encode("utf-16-le")
    for i in range(0, len(units), 2):
        c = units[i : i + 2].decode("utf-16-le", "surrogatepass")
        for down in (True, False):
            key, n = Key(1, down, 1, 13 if c == "\r" else 0, 0, c, 0), wintypes.DWORD()
            k.WriteConsoleInputW(h, ctypes.byref(key), 1, ctypes.byref(n))
    k.CloseHandle(h)


def wait_for(fine, seconds: float = 20) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if fine():
            return True
        time.sleep(0.05)
    return False


def main() -> None:
    what, exe = sys.argv[1:3]
    k.SetConsoleOutputCP(OLD_PAGE)
    k.SetConsoleCP(OLD_PAGE)
    k.SetConsoleCtrlHandler(None, False)  # whoever has started this may have turned Ctrl+C off
    out: dict[str, object] = {}
    with open("CONOUT$", "w") as console, open("CONIN$") as keys:
        if what == "screen":  # what it prints is there while it runs, in the right letters
            p = subprocess.Popen([exe], stdin=keys, stdout=console, stderr=console)
            out["seen"] = wait_for(lambda: "line 1" in screen())
            out["running"] = p.poll() is None
            k.SetConsoleCtrlHandler(None, True)
            k.GenerateConsoleCtrlEvent(0, 0)
            out["code"] = p.wait(20)
            out["screen"] = screen()
        elif what == "input":
            p = subprocess.Popen([exe], stdin=keys, stdout=subprocess.PIPE, stderr=console)
            type_keys("Grüße 😀\r\x1a\r")  # Ctrl+Z is the end of the input
            out["said"] = p.communicate(timeout=20)[0].decode()
        elif what == "shared":  # somebody else has the window too, so nobody waits for a key
            p = subprocess.Popen([exe], stdin=keys, stdout=console, stderr=console)
            out["ended"] = wait_for(lambda: p.poll() is not None)
            p.kill()
        elif what == "pipe":
            # `a | b`: the end of the first must not take the letters from the second
            quiet, pipe = subprocess.DEVNULL, subprocess.PIPE
            first = subprocess.Popen([sys.argv[3]], stdin=pipe, stdout=quiet, stderr=console)
            time.sleep(0.5)
            p = subprocess.Popen([exe], stdin=keys, stdout=console, stderr=console)
            out["seen"] = wait_for(lambda: "line 1" in screen())
            first.communicate(b"a\nb\n", timeout=20)
            out["then"] = k.GetConsoleOutputCP()
            k.SetConsoleCtrlHandler(None, True)
            k.GenerateConsoleCtrlEvent(0, 0)
            p.wait(20)
        elif what == "stop":  # Ctrl+C while the output waits in the buffer
            p = subprocess.Popen([exe], stdin=keys, stdout=subprocess.PIPE, stderr=console)
            time.sleep(1)
            k.SetConsoleCtrlHandler(None, True)
            k.GenerateConsoleCtrlEvent(0, 0)
            out["said"] = p.communicate(timeout=20)[0].decode()
            out["code"] = p.returncode
        out["page"] = k.GetConsoleOutputCP()
    if what == "wait":  # a window of its own, as after a double click
        p = subprocess.Popen([exe], creationflags=subprocess.CREATE_NO_WINDOW)
        # A program that does not wait has ended by then, also on a slow computer.
        ended = wait_for(
            lambda: p.poll() is not None, 3 if os.environ.get("SCEPTER_PAUSE") == "1" else 20
        )
        out["waits"] = not ended
        k.FreeConsole()
        if out["waits"] and k.AttachConsole(p.pid):
            out["screen"] = screen()
            type_keys("x\r")
        out["ended"] = wait_for(lambda: p.poll() is not None)
        if not out["ended"]:
            p.kill()
    sys.stdout.buffer.write(json.dumps(out).encode())


if __name__ == "__main__":
    end_together()
    main()
