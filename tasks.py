"""Cross-platform task runner for Scepter (replaces make). Standard library only.

Usage: python tasks.py <task> [args]    (python tasks.py help lists the tasks)
"""

from __future__ import annotations

import os
import platform
import shutil
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parent
# Not `from tools.awake`: another package with the name `tools` would be taken instead.
sys.path.insert(0, str(ROOT / "tools"))
from awake import stay_awake  # noqa: E402

# Programs that are built here stay here, not in the cache of the user.
os.environ.setdefault("SCEPTER_CACHE", str(ROOT / "target" / "scepter" / "cache"))
os.environ.setdefault("SCEPTER_CACHE_MB", "4000")
# A warning of the C compiler is an error here, and only here: never for users.
os.environ.setdefault("SCEPTER_WERROR", "1")
VENV = ROOT / ".venv"
VENV_PY = VENV / ("Scripts/python.exe" if os.name == "nt" else "bin/python")


def py() -> str:
    """The venv's Python if it exists; otherwise this Python (CI installs tools globally)."""
    return str(VENV_PY) if VENV_PY.exists() else sys.executable


def run(*cmd: str, ok: tuple[int, ...] = (0,)) -> None:
    """Print a command, run it from the repo root, and exit on failure.

    Arguments are passed as a list (no shell), so paths with spaces are safe.
    """
    print(f"$ {subprocess.list2cmdline(cmd)}", flush=True)
    try:
        code = subprocess.run(cmd, cwd=ROOT).returncode
    except FileNotFoundError:
        print(f"error: command not found: {cmd[0]}", file=sys.stderr)
        sys.exit(127)
    if code not in ok:
        print(f"error: command failed with exit code {code}", file=sys.stderr)
        sys.exit(code)


def setup(_: list[str]) -> None:
    if not VENV_PY.exists():
        # On Windows the default `python` may be newer; the project targets 3.12.
        base = ["py", "-3.12"] if os.name == "nt" and shutil.which("py") else [sys.executable]
        run(*base, "-m", "venv", str(VENV))
    run(str(VENV_PY), "-m", "pip", "install", "--upgrade", "pip")
    run(str(VENV_PY), "-m", "pip", "install", "-r", str(ROOT / "requirements-dev.txt"))
    # PyTorch is the reference for tensors, gradients and Orb; the CPU build is enough.
    index = "https://download.pytorch.org/whl/cpu"
    run(str(VENV_PY), "-m", "pip", "install", "torch", "--index-url", index)


def test(_: list[str]) -> None:
    # pytest exit code 5 means "no tests collected": fine before any exercise exists.
    run(py(), "-m", "pytest", ok=(0, 5))
    run("cargo", "test", "--workspace")


def lint(_: list[str]) -> None:
    run(py(), "-m", "ruff", "check", ".")
    run("cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings")


# Scepter programs that `scepter fmt` keeps in shape. Not tests/corpus: its programs are there for
# their odd layout and their errors.
SCT_DIRS = [
    "examples",
    "stdlib",
    "bench",
    *(
        f"tests/{d}"
        for d in (
            "conformance gpu llm memory modules native orb_vs_torch par properties python "
            "python_module stdlib"
        ).split()
    ),
]


def sct_fmt(*options: str) -> None:
    run("cargo", "build", "-q", "-p", "scepter-driver")
    exe = ROOT / "target" / "debug" / ("scepter.exe" if os.name == "nt" else "scepter")
    run(str(exe), "fmt", *SCT_DIRS, *options)


def fmt(_: list[str]) -> None:
    run(py(), "-m", "ruff", "format", ".")
    run("cargo", "fmt", "--all")
    sct_fmt()


def fmt_check(_: list[str]) -> None:
    run(py(), "-m", "ruff", "format", "--check", ".")
    run("cargo", "fmt", "--all", "--check")
    sct_fmt("--check")


def proto_test(_: list[str]) -> None:
    run(py(), "-m", "pytest", "prototype/tests")


def orb_test(args: list[str]) -> None:
    """Tensors, `grad` and Orb against PyTorch, on both back ends, with and without fusion, and
    with buffers that stop the program when something is read or written outside of them.
    --quick: only the default build."""
    modes = [[], ["--release"], ["--no-fuse"], ["--backend", "c"], ["--release", "--guard"]]
    modes = modes[:1] if "--quick" in args else modes
    run("cargo", "build", "-p", "scepter-driver")
    for mode in modes:
        for script in ("ops.py", "nn.py"):
            run(py(), str(ROOT / "tests" / "orb_vs_torch" / script), *mode)


def llm_test(args: list[str]) -> None:
    """Model files and tokenizers against the reference ones, and damaged files. With the models of
    tools/download_models.py if they are there. --only small|fuzz|tokens|real, --fuzz N."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "llm_test.py"), *args)


def tune_test(args: list[str]) -> None:
    """Kernels for every kind of processor, and measured settings: they change no result. With
    Intel's emulator (SCEPTER_SDE=path of sde.exe) also for processors that are not there. --suites:
    the large test suites on every level."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "tune_test.py"), *args)


def perplexity(args: list[str]) -> None:
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "llm_perplexity.py"), *args)


def check(args: list[str]) -> None:
    """Everything that must pass before a commit. --quick: skip the slow comparisons (the prototype
    and both back ends on every program, and all but one mode against PyTorch)."""
    fmt_check(args)
    lint(args)
    test(args)
    if "--quick" in args:
        run("cargo", "build", "-p", "scepter-driver")
        run(py(), str(ROOT / "tools" / "scep_test.py"), "--backend", "native")
        orb_test(args)
        llm_test(["--fuzz", "200", "--quick"])
        property_test(["--quick"])
        python_test(["--quick"])
        print("check --quick: all passed")
        return
    orb_test(args)
    llm_test([])
    tune_test([])
    proto_test(args)
    examples([])  # all 20 examples pass since the type checker (M5)
    conformance([])  # the Rust compiler against the prototype (Phase 2)
    # A program that counts, and one that uses the counts, print the same as always (profiles.md).
    scep = [py(), str(ROOT / "tools" / "scep_test.py"), "--backend", "native", "--profile"]
    run(*scep, "--dir", "examples", "--dir", "tests/native")
    ux_test([])
    property_test([])
    python_test([])
    if os.name == "nt":  # the laptop has a GPU; CI has a job of its own, with a software driver
        gpu_test([])
    if shutil.which("npm"):
        ext_test([])
    else:
        print("ext-test: skipped, Node.js is not installed (CI runs it)")
    print("check: all passed")


COMPILER_CRATES = [
    "scepter-syntax",
    "scepter-sema",
    "scepter-ir",
    "scepter-vizier",
    "scepter-codegen-c",
    "scepter-driver",
]


def compiler_test(_: list[str]) -> None:
    """Unit and snapshot tests of the Stage 0 compiler crates only (faster than `test`)."""
    run("cargo", "test", *[a for crate in COMPILER_CRATES for a in ("-p", crate)])


def conformance(args: list[str]) -> None:
    """Build `scepter`, then make it agree with the Python prototype on everything.

    1. the front end: tokens, AST and type-checker output of every program and 150 mutated ones;
    2. examples/ and tests/{conformance,modules,memory}/ on both backends: same stdout, stderr
       and exit code;
    3. the same programs compiled with --release (debug-only error cases skipped), and with
       --overflow-checks too, then many loops with random numbers (tools/overflow_test.py);
    4. every runnable program of the prototype's own tests (tests/corpus) on both backends;
    5. RC fuzzing (see `memory`);
    6. with clang: the C and the LLVM back end each on every program.
    Pass --full to also fuzz running programs (several minutes)."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "frontend_diff.py"), "--fuzz", "150")
    run(py(), str(ROOT / "tools" / "scep_test.py"), "--backend", "both")
    scep_test = str(ROOT / "tools" / "scep_test.py")
    run(py(), scep_test, "--backend", "native", "--release")
    full = "--full" in args
    some = [] if full else ["--dir", str(ROOT / "tests" / "conformance")]
    run(py(), scep_test, "--backend", "native", "--release", "--overflow-checks", *some)
    run(py(), str(ROOT / "tools" / "overflow_test.py"), *([] if full else ["--quick"]))
    fuzz = ["--fuzz", "300"] if "--full" in args else []
    run(py(), str(ROOT / "tools" / "run_diff.py"), *fuzz)
    memory(args)
    # 6. the LLVM back end (needs clang): the same programs again with it, and with --full the
    #    byte-for-byte comparison of the two back ends (tools/backend_diff.py, also run by CI).
    chosen = os.environ.get("SCEPTER_CC", "")  # the compiler scepter will use, if forced
    if shutil.which("clang") and (not chosen or "clang" in chosen):
        for backend in ("c", "llvm"):
            os.environ["SCEPTER_BACKEND"] = backend
            run(py(), str(ROOT / "tools" / "scep_test.py"), "--backend", "native")
        os.environ.pop("SCEPTER_BACKEND", None)
        if "--full" in args:
            run(py(), str(ROOT / "tools" / "backend_diff.py"))
    else:
        print("conformance: no clang, so the LLVM back end is not tested here")


def memory(args: list[str]) -> None:
    """RC fuzzing: random programs that share and mutate heap values must be leak-free (the debug
    leak tracker) and match the prototype. tests/memory/ runs with the other programs above.
    100 programs by default; --full runs 300 (as CI does)."""
    count = "300" if "--full" in args else "100"
    run(py(), str(ROOT / "tools" / "rc_fuzz.py"), "--count", count)
    run(py(), str(ROOT / "tools" / "loop_fuzz.py"), "--count", count)
    run(py(), str(ROOT / "tools" / "alias_test.py"))


def gpu_test(args: list[str]) -> None:
    """The Vulkan back end against the CPU and PyTorch. Fails when there is no GPU.
    --quick: without PyTorch. --device NAME: that device (llvmpipe: Mesa's software driver)."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "gpu_test.py"), *args)


def lsp_test(args: list[str]) -> None:
    """The language server: its unit tests, the scripts over stdio, and 500 fuzz cases.
    --long: an optimized build, 20,000 fuzz cases, every name of every program, and the speed."""
    if "--long" in args:
        os.environ["SCEPTER_FUZZ"] = "20000"
        os.environ["SCEPTER_ALL"] = "1"
        run("cargo", "test", "--release", "-p", "scepter-lsp", "--", "--nocapture")
    else:
        run("cargo", "test", "-p", "scepter-lsp")


def npm(*args: str) -> None:
    """npm in the folder of the VS Code extension, with its packages installed."""
    exe = shutil.which("npm")
    if exe is None:
        sys.exit("error: the extension needs Node.js 22 or newer (npm was not found)")
    folder = ROOT / "editors" / "vscode"
    if not (folder / "node_modules").exists():
        run(exe, "--prefix", str(folder), "ci")
    run(exe, "--prefix", str(folder), *args)


def ext_test(_: list[str]) -> None:
    """The VS Code extension: types, grammar, unit tests, and the tests inside a real VS Code.
    That one is downloaded once; its window is open for about a minute."""
    run("cargo", "build", "-p", "scepter-driver", "-p", "scepter-lsp")
    npm("test")


def vsix(args: list[str]) -> None:
    """Package the extension, with the language server for this system:
    editors/vscode/scepter-lang-<system>-<version>.vsix. --test: install it into a clean VS Code and
    run the tests there."""
    system = {"win32": "win32", "darwin": "darwin"}.get(sys.platform, "linux")
    arm = platform.machine().lower() in ("arm64", "aarch64")
    npm("run", "server")
    npm("run", "package", "--", "--target", f"{system}-{'arm64' if arm else 'x64'}")
    if "--test" in args:
        run("cargo", "build", "-p", "scepter-driver", "-p", "scepter-lsp")
        npm("run", "bundle")
        npm("run", "test:package")


def ux_test(args: list[str]) -> None:
    """What beginners meet: messages for common mistakes, consoles, crashes, paths."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "ux_test.py"), *args)
    guide = [str(p) for p in sorted((ROOT / "docs" / "guide").glob("*.md"))]
    skill = str(ROOT / "skills" / "scepter" / "SKILL.md")
    run(py(), str(ROOT / "tools" / "skill_test.py"), skill, *guide)


def property_test(args: list[str]) -> None:
    """`scepter test`, and the property tests of Scepter itself (tools/property_test.py)."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "property_test.py"), *args)


def python_test(args: list[str]) -> None:
    """Libraries of Python in Scepter programs (tools/python_test.py), with the Python of .venv."""
    run("cargo", "build", "-p", "scepter-driver")
    run(py(), str(ROOT / "tools" / "python_test.py"), *args)


def install_test(args: list[str]) -> None:
    """Make a package of the working tree and install it (tools/install_test.py). It downloads zig,
    up to 100 MB, and on Windows zig builds the libraries for linking first: one minute."""
    work = ROOT / "target" / "scepter"
    run("cargo", "build", "--release", "-p", "scepter-driver", "-p", "scepter-lsp")
    arm = platform.machine().lower() in ("arm64", "aarch64")
    system = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
    options = ["--system", f"{system}-{'arm64' if arm else 'x64'}", "--bin", "target/release"]
    if sys.platform == "win32":
        link = work / "link" / "x86_64-windows-gnu"
        if not link.is_dir():
            import ziglang

            zig = Path(ziglang.__file__).parent / "zig.exe"
            run(py(), str(ROOT / "tools" / "link_set.py"), str(link), "--zig", str(zig))
        options += ["--link", str(link)]
    dist = work / "dist"
    shutil.rmtree(dist, ignore_errors=True)
    run(py(), str(ROOT / "tools" / "package.py"), *options, "--out", str(dist))
    run(py(), str(ROOT / "tools" / "install_test.py"), "--dist", str(dist), *args)


def bench(args: list[str]) -> None:
    run(py(), str(ROOT / "bench" / "run_bench.py"), *args)


def bench_phase4(args: list[str]) -> None:
    run(py(), str(ROOT / "bench" / "phase4" / "run.py"), *args)


def bench_compare(args: list[str]) -> None:
    run(py(), str(ROOT / "bench" / "compare.py"), *args)


def lox(args: list[str]) -> None:
    run(py(), str(ROOT / "tools" / "lox_test.py"), *args)


def examples(args: list[str]) -> None:
    run(py(), str(ROOT / "tools" / "scep_test.py"), *args)


def scep(args: list[str]) -> None:
    if len(args) != 1:
        print('usage: python tasks.py scep "<file.scep>"', file=sys.stderr)
        sys.exit(2)
    # The prototype is not installed; point Python at it for the child process.
    os.environ["PYTHONPATH"] = str(ROOT / "prototype")
    run(py(), "-m", "scepter_proto", "run", args[0], ok=(0, 65, 70))


def help_(_: list[str]) -> None:
    print(__doc__)
    for name, (_fn, desc) in TASKS.items():
        print(f"  {name:<10} {desc}")


TASKS: dict[str, tuple[Callable[[list[str]], None], str]] = {
    "setup": (setup, "create .venv (Python 3.12) and install requirements-dev.txt"),
    "test": (test, "pytest, then cargo test --workspace"),
    "lint": (lint, "ruff check, then cargo clippy -D warnings"),
    "fmt": (fmt, "ruff format, then cargo fmt"),
    "fmt-check": (fmt_check, "check formatting without changing files"),
    "proto-test": (proto_test, "pytest on prototype/tests"),
    "check": (
        check,
        "everything, before every commit (--quick: without the slow comparisons)",
    ),
    "orb-test": (orb_test, "tensors, grad and Orb against PyTorch (--quick: one mode)"),
    "compiler-test": (compiler_test, "cargo test on the compiler crates only"),
    "conformance": (
        conformance,
        "the Rust compiler against the prototype (front end now; more per milestone)",
    ),
    "memory": (memory, "RC fuzzing: random programs must be leak-free and match the prototype"),
    "perplexity": (perplexity, "how well quantized models predict a text, against llama.cpp"),
    "tune-test": (tune_test, "kernels for every kind of processor, and measured settings"),
    "llm-test": (
        llm_test,
        "model files and language models (--only small|fuzz|tokens|tiny|real|model)",
    ),
    "gpu-test": (gpu_test, "the Vulkan back end (--quick, --device NAME)"),
    "lsp-test": (lsp_test, "the language server (--long: optimized, more fuzzing, latency)"),
    "ext-test": (ext_test, "the VS Code extension, in a real VS Code (needs Node.js)"),
    "ux-test": (ux_test, "common mistakes, consoles, crashes, paths, the guide, the agent skill"),
    "property-test": (property_test, "`scepter test` and the property tests of Scepter itself"),
    "python-test": (python_test, "libraries of Python in Scepter programs (docs/python.md)"),
    "install-test": (
        install_test,
        "package the compiler, install it in an empty home folder, remove it",
    ),
    "vsix": (vsix, "package the VS Code extension (--test: install it and test the package)"),
    "bench": (bench, "build and time the benchmarks (bench/run_bench.py); writes bench/RESULTS.md"),
    "bench-phase4": (bench_phase4, "Orb against PyTorch; writes bench/RESULTS-phase4.md"),
    "bench-compare": (
        bench_compare,
        "race the last release; fails when a row is 5% slower (--record NAME, --only orb|c)",
    ),
    "lox": (lox, "run the Lox suite, e.g. lox --upto 8 (also --only NN, -v)"),
    "examples": (examples, "run examples/*.scep against their # expect lines (--only NN, -v)"),
    "scep": (scep, 'run one Scepter file, e.g. scep "examples/01_hello.scep"'),
    "help": (help_, "list the tasks"),
}


def main() -> None:
    name = sys.argv[1] if len(sys.argv) > 1 else "help"
    if name not in TASKS:
        print(f"unknown task: {name}\n", file=sys.stderr)
        help_([])
        sys.exit(2)
    stay_awake()
    TASKS[name][0](sys.argv[2:])


if __name__ == "__main__":
    main()
