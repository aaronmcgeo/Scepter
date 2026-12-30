"""What somebody meets who uses Scepter for the first time.

    python tools/ux_test.py [--exe target/debug/scepter.exe] [--only WORD]

- `mistakes`: docs/mistakes.md. Every example there must give the help that stands below it, and
  the corrected program must compile.
- `run`: how programs end, and what they write (tests/ux/).
- `guide`: `scepter guide`, the manual in the program.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if sys.platform == "win32" else ""


@dataclass
class Mistake:
    title: str
    wrong: str
    says: str
    right: str


def mistakes(text: str) -> Iterator[Mistake]:
    fence = r"```scep\n(.*?)```\n"
    for found in re.finditer(
        rf"^### ([^\n]+)\n\n{fence}\n> ([^\n]+)\n\n{fence}", text, re.MULTILINE | re.DOTALL
    ):
        yield Mistake(*found.groups())


def program(text: str) -> str:
    """An example without `main` is the inside of one; its imports go to the top."""
    if "def " in text or "class " in text or "__name__" in text:
        return text
    lines = text.splitlines()
    top = [x for x in lines if x.startswith(("from ", "import "))]
    rest = [f"    {x}" if x else x for x in lines if x not in top]
    return "\n".join([*top, "", "", "def main():", *(rest or ["    pass"])]).lstrip("\n") + "\n"


def check(exe: Path, folder: Path, text: str) -> tuple[int, str]:
    file = folder / "a.scep"
    file.write_text(program(text), encoding="utf-8", newline="\n")
    r = subprocess.run([exe, "check", "a.scep"], cwd=folder, capture_output=True, encoding="utf-8")
    return r.returncode, r.stderr


# Where the guess about what was meant would be wrong: what has to be there, and what must not.
GUESSES = (
    ("x = 3\nif x is not 3:\n    print(x)\n", "write `!=`", "`==`"),
    ("sums = 0\nprint(sum)\n", "did you mean `sums`?", "loop"),
    ("times = 0\nprint(time)\n", "did you mean `times`?", "import"),
    ('s = "a"\nprint(s.count("a"))\n', "from std.string import count", "len(x)"),
    ("xs = [1]\nprint(xs.count(1))\n", "count in a loop", "len(x)"),
    ('n = 5\nprint("rest:", n % 2.5)\n', "decimals", "put the parts together"),
    (
        'struct P:\n    x: i64\n\n\ndef main():\n    p = P(\n        x="a",\n    )\n',
        "E0401",
        "first value",
    ),
    ("x = +5\n", "E0201", "`+=`"),
    ("x = 1\nmatch x:\n    case 1 | 2:\n        pass\n", "a `case` for each", "`or`"),
    ("s = {1, 2}\n", "set()", "empty dict"),
)


def test_mistakes(exe: Path, folder: Path) -> list[str]:
    text = (ROOT / "docs" / "mistakes.md").read_text(encoding="utf-8")
    all_of_them = list(mistakes(text))
    problems = []
    if len(all_of_them) != text.count("\n### "):
        problems.append("docs/mistakes.md: an example is not in the usual form")
    for m in all_of_them:
        code, said = check(exe, folder, m.wrong)
        if code != 65 or f"= help: {m.says}\n" not in said:
            problems.append(f"{m.title}: it does not say this (exit code {code}):\n{said}")
        code, said = check(exe, folder, m.right)
        if code != 0:
            problems.append(f"{m.title}: the corrected program does not compile:\n{said}")
    for text, good, bad in GUESSES:
        said = check(exe, folder, text)[1]
        if good not in said or bad in said:
            problems.append(f"{text}\nshould say {good!r} and not {bad!r}:\n{said}")
    print(f"mistakes: {len(all_of_them)} examples, {len(problems)} problems", flush=True)
    return problems


class Runs:
    """Programs that are built once and started in several ways."""

    def __init__(self, exe: Path, folder: Path) -> None:
        self.exe, self.folder = exe, folder
        self.problems: list[str] = []

    def build(self, name: str, text: str, *options: str) -> Path:
        source, out = self.folder / f"{name}.scep", self.folder / f"{name}{EXE}"
        source.write_text(program(text), encoding="utf-8", newline="\n")
        cmd = [self.exe, "build", source, "-o", out, *options]
        r = subprocess.run(cmd, capture_output=True, encoding="utf-8")
        if r.returncode != 0:
            raise SystemExit(f"{name} was not built:\n{r.stderr}")
        return out

    def check(self, what: str, fine: bool, said: object = "") -> None:
        print(f"  {'ok  ' if fine else 'FAIL'} {what}", flush=True)
        if not fine:
            print(f"       {said}", flush=True)
            self.problems.append(f"{what}: {said}")

    def console(self, what: str, *exe: Path, **env: str) -> dict[str, object]:
        cmd = [sys.executable, ROOT / "tests" / "ux" / "console.py", what, *exe]
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
        r = subprocess.run(
            cmd, capture_output=True, creationflags=flags, env=os.environ | env, timeout=90
        )
        if r.returncode != 0:
            raise SystemExit(r.stderr.decode(errors="replace"))
        return json.loads(r.stdout)


BUSY = "x = 0\nwhile True:\n    x = (x + 1) % 1000\n"
HELLO = 'print("line 1: Grüße 😀 漢字")\n'
DEEP = """def deep(n: i64) -> i64:
    if n == 0:
        return 0
    return deep(n - 1) + deep(n - 1) % 7 + 1


def main():
    print("before")
    print(deep(100000000))
"""
DEEP_THREAD = """def deep(n: i64) -> i64:
    if n == 0:
        return 0
    return deep(n - 1) + deep(n - 1) % 7 + 1


def main():
    out: list[i64] = [0, 0, 0, 0]
    par for i in range(4):
        out[i] = deep(100000000 + i)
    print(out)
"""
SILENT = """from std.fs import write_text
from std.io import write

write("a")
print(write_text("%s", "x"))
"""
FILES = """from std.fs import read_text, write_text
from std.env import args
import orb


model Net:
    w: Tensor[f32, 2]


def main():
    name = args()[0]
    print(write_text(name + "/ä.txt", "hello"))
    print(read_text(name + "/ä.txt"))
    net = Net(orb.ones(2))
    orb.save(net, name + "/ö.safetensors")
    orb.load(net, name + "/ö.safetensors")
    print(net.w)
"""


def test_run(exe: Path, folder: Path) -> list[str]:
    t = Runs(exe, folder)
    windows = sys.platform == "win32"
    busy = t.build("busy", HELLO + BUSY)
    endless = t.build("endless", 'while True:\n    print("line 1")\n')
    ask = "from std.io import read_line\n\nprint(read_line())\nprint(read_line())\n"
    ask = t.build("ask", ask)
    hello = t.build("hello", HELLO)

    if windows:
        # Without any console, and so without stdout: the work goes on
        done = folder / "done.txt"
        silent = t.build("silent", SILENT % done.as_posix())
        code = subprocess.Popen([silent], creationflags=subprocess.DETACHED_PROCESS).wait(20)
        t.check("a program without a console", code == 0 and done.exists(), code)
        r = t.console("screen", busy)
        t.check(
            "a line is on the screen while the program runs", bool(r["seen"] and r["running"]), r
        )
        t.check("umlauts and other letters are right", "Grüße" in str(r["screen"]), r)
        t.check("Ctrl+C ends it", r["code"] == 0xC000013A, r)
        t.check("and the console has its code page back", r["page"] == 850, r)
        r = t.console("pipe", busy, ask)
        t.check("the first program of a pipe leaves the letters alone", r["then"] == 65001, r)
        r = t.console("input", ask)
        t.check(
            "umlauts from the keyboard",
            str(r["said"]).split() == ['Some("Grüße', '😀")', "Nothing"],
            r,
        )
        r = t.console("wait", hello, SCEPTER_PAUSE="1")
        good = r["waits"] and r["ended"] and "PressEnter" in "".join(str(r["screen"]).split())
        t.check("a window of its own stays open until Enter", bool(good), r)
        r = t.console("shared", hello, SCEPTER_PAUSE="1")
        t.check("but not in the window of somebody else", bool(r["ended"]), r)
        for env in ({}, {"SCEPTER_PAUSE": "0"}):
            r = t.console("wait", hello, **env)
            t.check(f"but not when a program has started it {env}", not r["waits"], r)
        r = t.console("stop", busy)
        t.check("Ctrl+C loses no output", str(r["said"]).startswith("line 1: Grüße"), r)
    else:
        import pty

        done = folder / "done.txt"
        silent = t.build("silent", SILENT % done.as_posix())
        code = subprocess.run(["sh", "-c", '"$0" >&-', silent]).returncode
        t.check("a program without stdout", code == 0 and done.exists(), code)
        main_end, other_end = pty.openpty()
        p = subprocess.Popen([busy], stdout=other_end, stdin=subprocess.DEVNULL)
        seen = b""
        while b"\n" not in seen:
            seen += os.read(main_end, 1000)
        t.check("a line is on the screen while the program runs", p.poll() is None, seen)
        p.kill()
        p.wait()
        for sig in (signal.SIGINT, signal.SIGTERM):
            p = subprocess.Popen([busy], stdout=subprocess.PIPE)
            time.sleep(1)
            p.send_signal(sig)
            said = p.communicate(timeout=20)[0].decode()
            t.check(f"{sig.name} loses no output", said.startswith("line 1: Grüße"), said)
            t.check("and the program ends by it", p.returncode == -sig, p.returncode)
        # Stopped while the pipe is full: what was being written comes, once and completely.
        text = 'for i in range(100000):\n    print("number", i)\n' + BUSY
        p = subprocess.Popen([t.build("full", text)], stdout=subprocess.PIPE)
        time.sleep(1.5)
        p.send_signal(signal.SIGINT)
        time.sleep(0.5)
        said = p.communicate(timeout=20)[0].decode()
        fine = all(x == f"number {i}" for i, x in enumerate(said.split("\n")[:-1]))
        t.check("SIGINT with a full pipe", fine and len(said) >= 2 * 65536, (len(said), said[-50:]))
        # Many times in the middle of writing: every line has to be whole, and there only once.
        numbers = 'i = 0\nwhile True:\n    print("number", i)\n    i += 1\n'
        numbers = t.build("numbers", numbers, "--release")
        for k in range(20):
            p = subprocess.Popen([numbers], stdout=subprocess.PIPE)
            assert p.stdout
            first = p.stdout.read(1000 * (k + 1))
            p.send_signal(signal.SIGINT)
            lines = (first + p.stdout.read()).decode().split("\n")
            p.wait(20)
            fine = all(x == f"number {i}" for i, x in enumerate(lines[:-1]))
            if not fine or lines[-1] not in f"number {len(lines) - 1}":
                t.check("output in order after SIGINT", False, lines[-3:])

    p = subprocess.Popen([endless], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    assert p.stdout and p.stderr
    p.stdout.readline()
    p.stdout.close()
    try:
        code: int | None = p.wait(20)
    except subprocess.TimeoutExpired:
        p.kill()
        code = None
    said = p.stderr.read()
    t.check("it ends when nobody reads any more", code is not None and not said, (code, said))
    if Path("/dev/full").exists():
        with open("/dev/full", "wb") as full:
            r = subprocess.run([hello], stdout=full, stderr=subprocess.PIPE)
        t.check("a full disk is an error", r.returncode == 74 and b"No space" in r.stderr, r)

    def ends(name: str, text: str, code: int, *words: str, options: tuple[str, ...] = ()) -> None:
        out = t.build(name, text, *options)
        r = subprocess.run([out], capture_output=True, encoding="utf-8", timeout=60)
        fine = r.returncode == code and all(w in r.stdout + r.stderr for w in words)
        t.check(f"{name} {' '.join(options)}", fine, r)

    ends("deep", DEEP, 70, "before", "E0504", options=("--release",))
    ends("deep", DEEP, 70, "before", "E0504")
    ends("deep_thread", DEEP_THREAD, 70, "E0504", options=("--release",))
    ends("minus", "from std.env import exit\n\nexit(-1)\n", 0xFFFFFFFF if windows else 255)
    r = subprocess.run([exe, "run", folder / "minus.scep"], capture_output=True, encoding="utf-8")
    t.check("exit(-1) is no crash", "crashed" not in r.stderr and r.returncode != 70, r)
    wild = 'xs = [1, 2]\nprint("before")\ni = len(xs) * 1000000000000\nprint(xs[i])\n'
    words = ("before", "E0513", "--unchecked")
    ends("wild", wild, 70, *words, options=("--release", "--unchecked"))
    wild = """def main():
    xs = [1, 2, 3, 4]
    out: list[i64] = [0, 0, 0, 0]
    par for i in range(4):
        out[i] = xs[i * 1000000000000]
    print(out)
"""
    ends("wild_thread", wild, 70, "E0513", options=("--release", "--unchecked"))

    if windows:
        ask_version = f"(Get-Item -LiteralPath '{hello}').VersionInfo.ProductName"
        r = subprocess.run(
            ["powershell", "-NoProfile", "-Command", ask_version],
            capture_output=True,
            encoding="utf-8",
        )
        t.check("Windows knows what it is", r.stdout.strip() == "Scepter program", r)

    # `scepter run` gives the exit code on, also a large one of Windows
    file = folder / "code.scep"
    want = 300 if windows else 44
    file.write_text(program(f"from std.env import exit\n\nexit({want})\n"), encoding="utf-8")
    r = subprocess.run([exe, "run", file], capture_output=True)
    t.check("the exit code of the program", r.returncode == want, r)

    # A folder with other letters, and one with a very long name
    files = t.build("files", FILES)
    for name in ("Ä ö 😀", "/".join(["a long name " + "x" * 60] * 5)):
        there = folder / name
        long = Path(f"\\\\?\\{there.resolve()}") if windows else there
        long.mkdir(parents=True)
        cmd = [files, str(there)]
        r = subprocess.run(cmd, capture_output=True, encoding="utf-8", timeout=60)
        fine = r.returncode == 0 and 'Ok("hello")' in r.stdout
        t.check(f"files in {name[:14]}, {len(str(there))} letters", fine, r)
        t.check("with the right name", (long / "ö.safetensors").is_file(), list(long.iterdir()))
        # The relative path is short, and the whole one is not.
        parts = name.split("/")
        inside, rest = folder.joinpath(*parts[:2]), "/".join(parts[2:4]) or "."
        r = subprocess.run([files, rest], cwd=inside, capture_output=True, encoding="utf-8")
        t.check("the same from a folder above", r.returncode == 0 and 'Ok("hello")' in r.stdout, r)
        source = long / "a.scep"
        source.write_text(program('print("here")\n'), encoding="utf-8", newline="\n")
        r = subprocess.run([exe, "run", there / "a.scep"], capture_output=True, encoding="utf-8")
        t.check("and a program there", r.stdout == "here\n", r)

    # As many threads as there are processors for the program
    cores = t.build("cores", "from std.env import cores\n\nprint(cores())\n")
    if shutil.which("taskset"):
        r = subprocess.run(["taskset", "-c", "0", cores], capture_output=True, encoding="utf-8")
        t.check("taskset", r.stdout == "1\n", r)
    if sys.platform == "linux" and os.environ.get("CI") and shutil.which("docker"):
        cmd = ["docker", "run", "--rm", "--cpus", "1.5", "-v", f"{folder}:/t", "ubuntu:24.04"]
        r = subprocess.run([*cmd, "/t/cores"], capture_output=True, encoding="utf-8")
        if r.returncode == 125:
            print("  skipped: docker cannot fetch its image", flush=True)
        else:
            t.check("a container with 1.5 processors", r.stdout == "2\n", r)
    return t.problems


def test_guide(exe: Path, folder: Path) -> list[str]:
    """Pages, other words for them, errors, looking for a word, and a word that is nowhere."""
    problems = []
    for words, code, says in (
        ([], 0, "tensors"),
        (["tensors"], 0, "Tensor"),
        (["TENSORS"], 0, "Tensor"),
        (["numpy"], 0, "(This is `scepter guide "),
        (["errors"], 0, "E0401"),
        (["errors", "E0401"], 0, "E0401"),
        (["e0401"], 0, "E0401"),
        (["errors", "E9999"], 2, "E9999"),
        (["sort"], 0, "scepter guide collections"),
        (["par", "for"], 0, "scepter guide parallel"),
        (["qqqq"], 2, "nothing in the manual has `qqqq` in it"),
    ):
        # In an empty folder, and without the internet: everything is in the program.
        env = {**os.environ, "HTTPS_PROXY": "http://127.0.0.1:9"}
        r = subprocess.run(
            [exe, "guide", *words], capture_output=True, encoding="utf-8", cwd=folder, env=env
        )
        said = r.stdout if code == 0 else r.stderr
        if r.returncode != code or says not in said:
            problems.append(f"guide {words}: {r.returncode}, {(r.stdout + r.stderr)[:300]}")
    print(f"guide: 11 questions, {len(problems)} problems", flush=True)
    return problems


def test_notes(exe: Path, folder: Path) -> list[str]:
    """The text of a release: links lead to the repository, and code stays as it is."""
    from release_notes import with_links

    said = "`list[str](x)`, [a](docs/a.md), [b](https://b.c), [`d`](e.md) (docs/f.md) `(docs/g.md)`"
    want = (
        "`list[str](x)`, [a](R/docs/a.md), [b](https://b.c), [`d`](R/e.md) "
        "([docs/f.md](R/docs/f.md)) `(docs/g.md)`"
    )
    got = with_links(said, "R")
    print(f"notes: {'fine' if got == want else got}")
    return [] if got == want else [f"notes: {got}"]


TESTS = {
    "mistakes": test_mistakes,
    "run": test_run,
    "guide": test_guide,
    "notes": test_notes,
}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", type=Path, default=ROOT / "target" / "debug" / f"scepter{EXE}")
    ap.add_argument("--only", choices=TESTS)
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    problems = []
    for name, test in TESTS.items():
        if args.only in (None, name):
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
                problems += test(args.exe.resolve(), Path(t))
    if problems:
        raise SystemExit("\n".join(problems))
    print("ux_test: all passed")


if __name__ == "__main__":
    main()
