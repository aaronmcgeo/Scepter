"""Tests of Python in Scepter programs (docs/python.md).

1. Every program in tests/python, with the LLVM and the C back end and with --release. The
   comments in them are those of tools/scep_test.py, and two more:

     # needs: numpy              a package; without it the program is skipped, unless --all is given
     # expect stderr: <text>     somewhere in stderr there must be <text>

2. The programs in examples/python: that they run, and say what they should.

3. Modules for Python: tests/python_module, built in each of these ways, used by test_modules.py.

4. How a program finds Python: SCEPTER_PYTHON, VIRTUAL_ENV, PATH, and what it says when
   there is none or a wrong one.

Usage: python tools/python_test.py [--python EXE] [--all] [--quick] [--only NAME]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import scep_test
from scep_test import EXE, ROOT, Run, check_expectations, normalize, parse_expectations

PROGRAMS = ROOT / "tests" / "python"
MODELS = Path(os.environ.get("SCEPTER_MODELS", ROOT.parent / "scepter-models"))
NEEDS = re.compile(r"#\s*needs: ?(.*)")
EXPECT_STDERR = re.compile(r"#\s*expect stderr: ?(.*)")
# What says which Python is used, and what would change how it behaves
SETTINGS = ("SCEPTER_PYTHON", "VIRTUAL_ENV", "CONDA_PREFIX", "PYTHONPATH", "PYTHONHOME")


def environment(**more: str) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if k.upper() not in SETTINGS}
    # The colours of tracebacks (3.13) and the encoding do not depend on where the test runs.
    env["NO_COLOR"] = "1"
    return {**env, **more}


def scepter(
    *args: str, env: dict[str, str], cwd: Path = ROOT, timeout: int = 300, text: str = ""
) -> Run:
    done = subprocess.run(
        [str(EXE), *args],
        cwd=cwd,
        env=env,
        input=text.encode(),
        capture_output=True,
        timeout=timeout,
    )
    out, err = (normalize(s.decode("utf-8", "replace")) for s in (done.stdout, done.stderr))
    return Run(done.returncode, out, err)


def has(python: str, package: str) -> bool:
    done = subprocess.run([python, "-c", f"import {package}"], capture_output=True)
    return done.returncode == 0


# ---- the programs ----


def ways(quick: bool) -> list[tuple[str, dict[str, str], list[str]]]:
    """Name, settings and options of each way to build a program."""
    chosen = os.environ.get("SCEPTER_CC", "")
    clang = shutil.which("clang") is not None and (not chosen or "clang" in chosen)
    found = [("llvm", {"SCEPTER_BACKEND": "llvm"}, [])] if clang else []
    if quick and found:
        return found
    found.append(("c", {"SCEPTER_BACKEND": "c"}, []))
    return [*found, ("release", {}, ["--release"])]


def run_program(path: Path, python: str, way: tuple[str, dict[str, str], list[str]]) -> list[str]:
    source = path.read_text(encoding="utf-8")
    name, settings, options = way
    env = environment(SCEPTER_PYTHON=python, **settings)
    run = scepter("run", path.relative_to(ROOT).as_posix(), *options, env=env)
    problems = check_expectations(name, run, parse_expectations(source))
    for text in EXPECT_STDERR.findall(source):
        if text not in run.stderr:
            problems.append(f"{name}: not in stderr: {text}")
    if "expect runtime error" in source and run.stderr.count("error[") != 1:
        problems.append(f"{name}: {run.stderr.count('error[')} errors, wanted one")
    quiet = "expect runtime error" in source or "expect error" in source
    if run.stderr.strip() and not quiet and "expect stderr" not in source:
        problems.append(f"{name}: something in stderr")
    if problems:
        problems += [f"  | {line}" for line in run.stderr.splitlines()[:8]]
    return problems


# ---- modules for Python ----


def modules(python: str, way: tuple[str, dict[str, str], list[str]], work: Path) -> str:
    name, settings, options = way
    if "-fsanitize" in os.environ.get("SCEPTER_CFLAGS", ""):
        return "skipped: Python itself is not built for the sanitizers"
    folder = work / f"modules ü {name}"
    folder.mkdir()
    debug = [] if options else ["--debug"]
    for module in ("shapes", "second", "stubborn", "broken"):
        file = f"tests/python_module/{module}.scep"
        built = scepter(
            "build",
            "--python-module",
            module,
            file,
            *debug,
            "-o",
            str(folder),
            env=environment(**settings),
        )
        if built.code != 0 or built.stderr:
            return f"{name}: {built}"
    for file in ("test_modules.py", "test_stubborn.py"):
        test = str(ROOT / "tests" / "python_module" / file)
        kind = "debug" if debug else "release"
        command = [python, "-X", "faulthandler", test, str(folder), kind]
        env = environment(PYTHONIOENCODING="utf-8", PYTHONDONTWRITEBYTECODE="1")
        done = subprocess.run(command, env=env, capture_output=True, timeout=600)
        said = (done.stdout + done.stderr).decode("utf-8", "replace").strip()
        if done.returncode != 0:
            return f"{name}, {file}: exit code {done.returncode}\n{said}"
    return ""


# ---- the examples ----


def example(name: str, python: str, *args: str, options: tuple[str, ...] = ()) -> Run:
    env = environment(SCEPTER_PYTHON=python)
    return scepter("run", *options, f"examples/python/{name}.scep", "--", *args, env=env)


class Answers(BaseHTTPRequestHandler):
    """A website for examples/python/fetch_json.scep: nothing in the tests needs the internet."""

    def do_GET(self) -> None:
        found = self.path == "/project"
        body = json.dumps({"full_name": "a/b", "stargazers_count": 41, "language": None})
        self.send_response(200 if found else 404)
        self.end_headers()
        self.wfile.write(body.encode())

    def log_message(self, format: str, *args: object) -> None:
        pass


def plot_loss(python: str, work: Path) -> str:
    picture = work / "loss ü.png"
    run = example("plot_loss", python, str(picture))
    good = run.code == 0 and picture.is_file() and picture.read_bytes()[1:4] == b"PNG"
    return "" if good and "saved" in run.stdout else f"{run}"


def pandas_table(python: str, work: Path) -> str:
    run = example("pandas_table", python)
    good = run.code == 0 and "on average 2.6 away" in run.stdout and not run.stderr
    return "" if good else f"{run}"


def fetch_json(python: str, work: Path) -> str:
    with ThreadingHTTPServer(("127.0.0.1", 0), Answers) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        address = f"http://127.0.0.1:{server.server_port}"
        good = example("fetch_json", python, address + "/project")
        bad = example("fetch_json", python, address + "/nothing")
        server.shutdown()
    gone = example("fetch_json", python, address + "/project")
    wanted = "a/b has 41 stars\nwritten in nothing that GitHub knows\n"
    if good.stdout != wanted:
        return f"{good}"
    if bad.stdout != "could not get it: HTTPError\n":
        return f"{bad}"
    return "" if gone.stdout.startswith("could not get it: Conn") else f"{gone}"


def tokenizers_race(python: str, work: Path) -> str:
    file = MODELS / "smollm2-135m" / "tokenizer.json"
    if not file.is_file():
        return f"skipped: {file} is not there (tools/download_models.py)"
    run = example("tokenizers_race", python, str(file))
    return "" if "the same: True" in run.stdout else f"{run}"


EXAMPLES: list[tuple[str, Callable[[str, Path], str]]] = [
    ("plot_loss", plot_loss),
    ("pandas_table", pandas_table),
    ("fetch_json", fetch_json),
    ("tokenizers_race", tokenizers_race),
]


# ---- finding Python ----

WHICH = """from python import sys

def main():
    print("prefix", sys.prefix)
    print("version", sys.version_info[0], sys.version_info[1])
"""


class Finding:
    def __init__(self, python: str, work: Path) -> None:
        self.python = python
        self.program = work / "which one.scep"
        self.program.write_text(WHICH, encoding="utf-8")
        self.work = work

    def run(self, **settings: str) -> Run:
        return scepter("run", str(self.program), env=environment(**settings))

    def ask(self, code: str) -> str:
        done = subprocess.run([self.python, "-c", code], capture_output=True, check=True)
        return done.stdout.decode("utf-8").strip()

    def fake(self, answer: str) -> str:
        """An interpreter that gives this answer to every question."""
        if os.name == "nt":
            path = self.work / "fake.cmd"
            lines = "".join(f"echo.{line}\r\n" for line in answer.split("\n"))
            path.write_text(f"@echo off\r\n{lines}", encoding="utf-8", newline="")
        else:
            path = self.work / "fake"
            path.write_text(f"#!/bin/sh\ncat <<'END'\n{answer}\nEND\n", encoding="utf-8")
            path.chmod(0o755)
        return str(path)

    # Each of them gives a problem, or "".

    def scepter_python(self) -> str:
        run = self.run(SCEPTER_PYTHON=self.python)
        prefix = self.ask("import sys; print(sys.prefix)")
        return "" if f"prefix {prefix}\n" in run.stdout else f"wanted {prefix}, got {run}"

    def virtual_environment(self) -> str:
        folder = self.work / "an environment ü"
        subprocess.run(
            [self.python, "-m", "venv", "--without-pip", str(folder)],
            check=True,
            capture_output=True,
        )
        # A package that only this environment has
        inside = next(folder.glob("[Ll]ib/**/site-packages"))
        (inside / "only_here.py").write_text("name = 'only here'\n", encoding="utf-8")
        program = self.work / "package.scep"
        program.write_text(
            "from python import only_here\n\ndef main():\n    print(only_here.name)\n",
            encoding="utf-8",
        )
        run = scepter("run", str(program), env=environment(VIRTUAL_ENV=str(folder)))
        return "" if run.stdout == "only here\n" else f"{run}"

    def on_the_path(self) -> str:
        folder = self.ask("import os, sys; print(os.path.dirname(sys.executable))")
        env = environment()
        env["PATH"] = folder + os.pathsep + env["PATH"]
        run = scepter("run", str(self.program), env=env)
        version = self.ask("import sys; print(*sys.version_info[:2])")
        # Another one can be meant by `python3`; that one was found is what counts.
        good = run.code == 0 and (os.name != "nt" or f"version {version}\n" in run.stdout)
        return "" if good else f"wanted {version}, got {run}"

    def message(self, wanted: str, **settings: str) -> str:
        run = self.run(**settings)
        good = run.code == 70 and "error[E0514]" in run.stderr and wanted in run.stderr
        return "" if good else f"wanted {wanted!r}, got {run}"

    def not_there(self) -> str:
        return self.message("does not start", SCEPTER_PYTHON=str(self.work / "nothing"))

    def too_old(self) -> str:
        return self.message("3.10 is the oldest", SCEPTER_PYTHON=self.fake("3\n9\n64\n0\nx\ny"))

    def of_32_bits(self) -> str:
        return self.message("for 32 bits", SCEPTER_PYTHON=self.fake("3\n12\n32\n0\nx\ny"))

    def free_threaded(self) -> str:
        return self.message("free-threaded", SCEPTER_PYTHON=self.fake("3\n13\n64\n1\nx\ny"))

    def without_library(self) -> str:
        return self.message("no shared library", SCEPTER_PYTHON=self.fake("3\n12\n64\n0\nx\n"))

    def none_at_all(self) -> str:
        built = self.work / ("which.exe" if os.name == "nt" else "which")
        done = scepter("build", str(self.program), "-o", str(built), env=environment())
        if done.code != 0:
            return f"{done}"
        env = environment(PATH=str(self.work))
        # Windows finds its launcher `py` without PATH too. It shall look for one that is not there.
        env["PY_PYTHON3"] = "3.99"
        run = subprocess.run([str(built)], env=env, capture_output=True)
        good = run.returncode == 70 and b"no Python was found" in run.stderr
        return "" if good else f"{run}"

    def a_struct_py(self) -> str:
        """Modules in the current folder with the names of those that are needed to find Python."""
        folder = self.work / "names"
        folder.mkdir()
        for name in ("struct", "sysconfig", "os"):
            (folder / f"{name}.py").write_text("raise ValueError\n", encoding="utf-8")
        env = environment(SCEPTER_PYTHON=self.python)
        run = scepter("run", str(self.program), env=env, cwd=folder)
        return "" if "version 3" in run.stdout else f"{run}"

    def too_long(self) -> str:
        return self.message("too long", SCEPTER_PYTHON=str(self.work / ("x" * 1100)))

    def a_module_next_to_the_program(self) -> str:
        (self.work / "neighbour.py").write_text("x = 5\n", encoding="utf-8")
        program = self.work / "uses.scep"
        program.write_text(
            "from python import neighbour, sys\n\ndef main():\n"
            "    print(neighbour.x, sys.argv[1:])\n",
            encoding="utf-8",
        )
        env = environment(SCEPTER_PYTHON=self.python)
        run = scepter("run", str(program), "--", "one", "zwei ü", env=env)
        return "" if run.stdout == "5 ['one', 'zwei ü']\n" else f"{run}"

    def exit_with_a_text(self) -> str:
        """`sys.exit("bye")` writes the text and gives 1, once, also in a `try`."""
        program = self.work / "bye.scep"
        program.write_text(
            'from python import sys\n\ntry:\n    sys.exit("bye")\n'
            "except PyError as e:\n    print(e.kind)\n",
            encoding="utf-8",
        )
        run = scepter("run", str(program), env=environment(SCEPTER_PYTHON=self.python))
        return "" if run == Run(1, "", "bye\n") else f"{run}"

    def an_error_while_cleaning(self) -> str:
        """What a failed case had is freed, `__del__` calls the program, and that fails too."""
        program = self.work / "cleaning.scep"
        program.write_text(
            "from python import builtins, last\n\n\nstruct Holder:\n    what: py\n\n\n"
            "def wrong(n: i64) -> i64:\n    xs = [1]\n    return xs[n + 5]\n\n\n"
            'def wrong_too(n: i64) -> i64:\n    return i64(builtins.int("no"))\n\n\n'
            "@property_test(cases=5)\ndef first(n: i64) -> bool:\n"
            "    h = Holder(last.Last(wrong))\n    ys = [n]\n"
            "    return ys[3] == 1 and bool(h.what)\n\n\n"
            "@property_test(cases=5)\ndef second(n: i64) -> bool:\n"
            "    h = Holder(last.Last(wrong_too))\n    ys = [n]\n"
            "    return ys[3] == 1 and bool(h.what)\n\n\n"
            "@property_test(cases=5)\ndef third(n: i64) -> bool:\n"
            "    return int(builtins.int(n)) == n\n",
            encoding="utf-8",
        )
        (self.work / "last.py").write_text(
            "class Last:\n    def __init__(self, f):\n        self.f = f\n\n"
            "    def __del__(self):\n        self.f(1)\n",
            encoding="utf-8",
        )
        for options in ([], ["--release"]):
            env = environment(SCEPTER_PYTHON=self.python)
            run = scepter("test", str(program), *options, env=env)
            wanted = (
                "the index is 3",
                "--replay first:0",
                "--replay second:0",
                "1 passed, 2 failed",
            )
            if run.code != 1 or not all(w in run.stdout for w in wanted):
                return f"{options}: {run}"
        return ""

    def an_error_in_a_property_test(self) -> str:
        """In a function that Python called: Python still ends in order afterwards."""
        program = self.work / "test.scep"
        program.write_text(
            "from python import atexit, builtins\n\n\n"
            "def wrong(n: i64) -> i64:\n    xs = [1]\n    return xs[n]\n\n\n"
            "@property_test(cases=5)\ndef fails(n: i64) -> bool:\n"
            '    atexit.register(builtins.print, "in order")\n'
            "    all = builtins.list(builtins.map(wrong, [5]))\n    return len(all) == 1\n",
            encoding="utf-8",
        )
        run = scepter("test", str(program), env=environment(SCEPTER_PYTHON=self.python))
        good = run.code == 1 and "in order" in run.stdout and "error[E0502]" in run.stdout
        if not good:
            return f"{run}"
        # Neither `except` in Python nor `try` in the program hides an error of the program itself,
        # and a function of Python can be in between more than once.
        program.write_text(
            "from python import builtins, functools, helper\n\n\n"
            "def wrong(n: i64) -> i64:\n    xs = [1]\n    return xs[n]\n\n\n"
            "def outer(n: i64) -> i64:\n    return int(helper.quiet(wrong, n))\n\n\n"
            "@property_test(cases=30)\ndef fails(n: i64) -> bool:\n    try:\n"
            "        return int(helper.quiet(outer, 5)) >= -1\n"
            "    except PyError as e:\n        return True\n",
            encoding="utf-8",
        )
        (self.work / "helper.py").write_text(
            "def quiet(f, n):\n    try:\n        return f(n)\n"
            "    except Exception:\n        return -1\n",
            encoding="utf-8",
        )
        run = scepter("test", str(program), env=environment(SCEPTER_PYTHON=self.python))
        good = run.code == 1 and "error[E0502]" in run.stdout and "crash" not in run.stderr
        if not good:
            return f"{run}"
        # Somebody in Python catches everything, and the program would try again for ever. And an
        # exception in `__exit__`, on the way out, does not keep the blocks around it open.
        program.write_text(
            "from python import helper\n\n\n"
            "def wrong(n: i64) -> i64:\n    xs = [1]\n    return xs[n]\n\n\n"
            "@property_test(cases=1)\ndef again(n: i64) -> bool:\n    done = False\n"
            "    while not done:\n        done = int(helper.silent(wrong, 5)) >= 0\n"
            "    return done\n\n\n"
            "@property_test(cases=1)\ndef later(n: i64) -> bool:\n    i = 0\n    while i >= 0:\n"
            '        with helper.Told("D"):\n            helper.deletes(wrong, 5)\n'
            "        i += 1\n    return True\n\n\n"
            "@property_test(cases=1)\ndef exits(n: i64) -> bool:\n"
            '    with helper.Told("A"):\n        with helper.Told("B", True):\n'
            "            return wrong(5) == 0\n    return True\n\n\n"
            "@property_test(cases=1)\ndef passes(n: i64) -> bool:\n"
            '    with helper.Told("C"):\n        return int(helper.silent(abs_of, -5)) == 5\n'
            "    return True\n\n\n"
            "def abs_of(n: i64) -> i64:\n    return -n\n",
            encoding="utf-8",
        )
        (self.work / "helper.py").write_text(
            "def silent(f, n):\n    while True:\n        try:\n            return f(n)\n"
            "        except BaseException:\n            return -1\n\n\n"
            "class Last:\n    def __del__(self):\n        self.f(self.n)\n\n\n"
            "def deletes(f, n):\n    last = Last()\n    last.f, last.n = f, n\n\n\n"
            "class Told:\n    def __init__(self, name, wrong=False):\n"
            "        self.name, self.wrong = name, wrong\n\n"
            "    def __enter__(self):\n        return self\n\n"
            "    def __exit__(self, kind, value, trace):\n"
            '        print("out", self.name, flush=True)\n'
            "        if self.wrong:\n            raise ValueError('no way out')\n",
            encoding="utf-8",
        )
        run = scepter("test", str(program), env=environment(SCEPTER_PYTHON=self.python))
        good = run.code == 1 and run.stdout.count("error[E0502]") == 3 and "1 passed" in run.stdout
        good = good and all(f"out {name}" in run.stdout for name in "ABCD")
        return "" if good and "crash" not in run.stderr else f"{run}"

    def cores_left_to_the_system(self) -> str:
        """`SCEPTER_PIN=off`: the same program, and no thread has a core of its own."""
        program = PROGRAMS / "45_free_cores.scep"
        env = environment(SCEPTER_PYTHON=self.python, SCEPTER_PIN="off")
        run = scepter("run", str(program), env=env)
        lines = program.read_text(encoding="utf-8").splitlines()
        want = "".join(x.removeprefix("# expect: ") + "\n" for x in lines if "# expect: " in x)
        return "" if run == Run(0, want, "") else f"{run}"

    def without_python(self) -> str:
        """A program that does not use Python has nothing of it in it."""
        program = self.work / "plain.scep"
        program.write_text("def main():\n    print(1)\n", encoding="utf-8")
        built = self.work / "plain.exe"
        done = scepter("build", str(program), "-o", str(built), env=environment())
        if done.code != 0:
            return f"{done}"
        return "the bridge is in it" if b"Py_InitializeEx" in built.read_bytes() else ""


def missing_packages(python: str, path: Path) -> list[str]:
    needs = NEEDS.findall(path.read_text(encoding="utf-8"))
    return [p for line in needs for p in line.split() if not has(python, p)]


def finding(python: str, work: Path) -> list[tuple[str, Callable[[], str]]]:
    f = Finding(python, work)
    return [
        ("SCEPTER_PYTHON", f.scepter_python),
        ("a virtual environment", f.virtual_environment),
        ("on the PATH", f.on_the_path),
        ("a path that is wrong", f.not_there),
        ("too old", f.too_old),
        ("32 bits", f.of_32_bits),
        ("free-threaded", f.free_threaded),
        ("no shared library", f.without_library),
        ("no Python at all", f.none_at_all),
        ("a struct.py in the current folder", f.a_struct_py),
        ("a path that is too long", f.too_long),
        ("a module next to the program, and arguments", f.a_module_next_to_the_program),
        ("sys.exit with a text", f.exit_with_a_text),
        ("an error in a property test", f.an_error_in_a_property_test),
        ("an error in `__del__` after a property test", f.an_error_while_cleaning),
        ("SCEPTER_PIN=off", f.cores_left_to_the_system),
        ("a program without Python", f.without_python),
    ]


def main() -> int:
    parser = argparse.ArgumentParser(description="Tests of Python in Scepter programs.")
    parser.add_argument("--python", default=sys.executable, help="the Python that programs use")
    parser.add_argument("--all", action="store_true", help="a package that is missing is an error")
    parser.add_argument("--quick", action="store_true", help="only one way to build each program")
    parser.add_argument("--only", default="", help="only tests with this in their name")
    args = parser.parse_args()
    os.environ.setdefault("SCEPTER_CACHE", str(scep_test.BUILT / "cache"))
    version = subprocess.run([args.python, "--version"], capture_output=True, text=True)
    print(f"{version.stdout.strip()}: {args.python}")

    passed = failed = skipped = 0
    paths = [p for p in sorted(PROGRAMS.glob("[0-9]*.scep")) if args.only in p.name]

    def program(path: Path) -> tuple[list[str], list[str]]:
        missing = [] if args.all else missing_packages(args.python, path)
        if missing:
            return missing, []
        return [], [p for w in ways(args.quick) for p in run_program(path, args.python, w)]

    # Two at a time: the C compiler needs much memory.
    with ThreadPoolExecutor(max_workers=2) as pool:
        for path, (missing, problems) in zip(paths, pool.map(program, paths), strict=True):
            if missing:
                print(f"SKIP  {path.name} (this Python has no {', '.join(missing)})")
                skipped += 1
                continue
            print(f"{'FAIL' if problems else 'PASS'}  {path.name}", flush=True)
            for problem in problems:
                print(f"      {problem}")
            failed += bool(problems)
            passed += not problems

    with tempfile.TemporaryDirectory(prefix="scepter python ", ignore_cleanup_errors=True) as d:
        tests: list[tuple[str, Callable[[], str]]] = finding(args.python, Path(d))
        for way in ways(args.quick):
            tests.append((f"modules ({way[0]})", partial(modules, args.python, way, Path(d))))
        for name, run in EXAMPLES:
            path = ROOT / "examples" / "python" / f"{name}.scep"
            missing = [] if args.all else missing_packages(args.python, path)
            skip = f"skipped: this Python has no {', '.join(missing)}" if missing else ""
            tests.append((path.name, partial(run, args.python, Path(d))))
            if skip:
                tests[-1] = (path.name, partial(str, skip))
        for name, test in tests:
            if args.only not in name:
                continue
            problem = test()
            if problem.startswith("skipped: "):
                print(f"SKIP  {name} ({problem[9:]})")
                skipped += 1
                continue
            print(f"{'FAIL' if problem else 'PASS'}  {name}")
            if problem:
                print(f"      {problem}")
            failed += bool(problem)
            passed += not problem
    print(f"\n{passed} passed, {failed} failed, {skipped} skipped")
    if passed + failed + skipped == 0:
        print("error: no test has this in its name")
        return 2
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
