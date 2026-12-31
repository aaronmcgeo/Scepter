"""Installs a package as a user would, on a computer that seems to have no compiler, and removes it.

    python tools/install_test.py --dist FOLDER [--zig FOLDER] [--settings]

FOLDER has the archive for this system and its checksum (tools/package.py). Everything happens in a
new home folder, and only the programs of the system itself are on PATH, without any compiler: so
the first program needs the C compiler that Scepter fetches. This takes it from ziglang.org once (up
to 100 MB); --zig names a folder that has the archive already. --settings also tests PATH and
Settings > Apps, which changes the real settings of this user on Windows: only for a machine that is
thrown away afterwards, in CI.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import zipfile
from collections.abc import Callable
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
HELLO = 'def main():\n    print("Hello, world!")\n'
COMPILERS = ("clang", "gcc", "cc", "c++", "g++", "zig", "cl", "ld", "ld.lld", "as", "tcc")


class Computer:
    """A home folder, and what is on PATH."""

    def __init__(self, home: Path, releases: Path, zig: Path) -> None:
        self.home = home
        self.dir = home / "AppData/Local/Programs/Scepter" if WINDOWS else home / ".scepter"
        keep = ("SystemRoot", "SystemDrive", "ComSpec", "PATHEXT", "PSModulePath", "LANG")
        keep += ("NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "HTTPS_PROXY", "USERNAME")
        self.env = {k: os.environ[k] for k in keep if k in os.environ}
        temp = home / "temp"
        temp.mkdir(parents=True)
        self.env |= {"HOME": str(home), "USERPROFILE": str(home), "TEMP": str(temp)}
        self.env |= {"TMP": str(temp), "TMPDIR": str(temp), "SHELL": "/bin/bash"}
        self.env["LOCALAPPDATA"] = str(home / "AppData" / "Local")
        self.env["SCEPTER_RELEASES"] = releases.as_uri()
        self.env["SCEPTER_ZIG_URL"] = zig.as_uri()
        if WINDOWS:
            # The types of files of whoever runs this stay as they are.
            self.classes = rf"Software\ScepterInstallTest{os.getpid()}"
            self.env["SCEPTER_CLASSES"] = self.classes
            root = os.environ["SystemRoot"]
            shell = rf"{root}\System32\WindowsPowerShell\v1.0"
            self.env["PATH"] = rf"{root}\System32;{root};{shell}"
        else:
            self.env["PATH"] = str(self.without_compilers())

    def without_compilers(self) -> Path:
        """Links to everything in /usr/bin and /bin except compilers and what belongs to them."""
        folder = self.home / "programs"
        folder.mkdir()
        for name in ("/usr/bin", "/bin", "/usr/sbin", "/sbin"):
            for program in Path(name).iterdir() if Path(name).is_dir() else ():
                plain = program.name.split("-")[0]
                known = any(c in program.name.split("-") for c in COMPILERS)
                if plain in COMPILERS or known or program.name in ("xcrun", "xcodebuild"):
                    continue
                # Some systems have links that lead nowhere; `exists` does not see those.
                if not os.path.lexists(folder / program.name):
                    (folder / program.name).symlink_to(program)
        return folder

    def run(self, *cmd: object, ok: bool = True, **env: str) -> subprocess.CompletedProcess[str]:
        r = subprocess.run(
            [*map(str, cmd)],
            env=self.env | env,
            cwd=self.home / "temp",
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        if (r.returncode == 0) != ok:
            raise SystemExit(f"{cmd}: exit code {r.returncode}\n{r.stdout}\n{r.stderr}")
        return r

    def install(
        self, *options: str, ok: bool = True, **env: str
    ) -> subprocess.CompletedProcess[str]:
        if WINDOWS:
            script = ROOT / "install" / "install.ps1"
            shell = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script]
            return self.run(*shell, *options, ok=ok, **env)
        return self.run("sh", ROOT / "install" / "install.sh", *options, ok=ok, **env)

    def uninstall(
        self, *options: str, folder: Path | None = None, ok: bool = True, **env: str
    ) -> subprocess.CompletedProcess[str]:
        folder = folder or self.dir
        if WINDOWS:
            script = folder / "uninstall.ps1"
            shell = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script]
            return self.run(*shell, *options, ok=ok, **env)
        return self.run("sh", folder / "uninstall.sh", *options, ok=ok, **env)

    def scepter(
        self, *args: object, ok: bool = True, **env: str
    ) -> subprocess.CompletedProcess[str]:
        return self.run(self.dir / "bin" / f"scepter{EXE}", *args, ok=ok, **env)


def user_path() -> str:
    import winreg

    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment") as key:
        return str(winreg.QueryValueEx(key, "Path")[0])


def class_value(c: Computer, name: str) -> str | None:
    """The value of a key in the types of files."""
    import winreg

    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, rf"{c.classes}\{name}") as key:
            return str(winreg.QueryValueEx(key, "")[0])
    except FileNotFoundError:
        return None


def set_class(c: Computer, name: str, value: str | None) -> None:
    import winreg

    if value is None:
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, rf"{c.classes}\{name}")
    else:
        winreg.SetValue(winreg.HKEY_CURRENT_USER, rf"{c.classes}\{name}", winreg.REG_SZ, value)


def test_file_type(c: Computer) -> None:
    """After an installation: the Explorer, or the desktop on Linux, knows .scep files."""
    if WINDOWS:
        kind = "Scepter.SourceFile"
        check("the Explorer knows .scep", class_value(c, ".scep") == kind)
        check("under this name", class_value(c, kind) == "Scepter Source File")
        icon = class_value(c, rf"{kind}\DefaultIcon")
        check("with an icon", icon is not None and Path(icon).read_bytes()[:4] == b"\0\0\1\0", icon)
        run = class_value(c, rf"{kind}\shell\run\command") or ""
        check("it can be run with the right mouse button", "scepter.exe" in run, run)
        double = class_value(c, rf"{kind}\shell") or ""
        opens = class_value(c, rf"{kind}\shell\{double}\command") or ""
        check("a double click runs nothing", double == "open" and "scepter.exe" not in opens, opens)
        # What the Explorer does with this command, with names that mean something to a command line
        for name in ("a & b", "%OS%", "50% off ^!x!"):
            file = c.home / "temp" / "work" / f"{name}.scep"
            file.write_text('print("from the Explorer")\n', encoding="utf-8")
            line = run.replace("%1", str(file))
            env = c.env | {"OS": "Windows_NT"}  # everybody has it; without it `%OS%` stays as it is
            r = subprocess.run(
                line, env=env, stdin=subprocess.DEVNULL, capture_output=True, cwd=c.home
            )
            works = b"from the Explorer" in r.stdout
            check(f"and that command works, with {name}", works, (line, r))
            check("and waits for a key", len(r.stdout.splitlines()) > 1, r.stdout)
            file.unlink()
    elif sys.platform == "linux":
        data = c.home / ".local" / "share"
        check("the desktop knows .scep", (data / "mime" / "packages" / "scepter.xml").is_file())
        icons = data / "icons" / "hicolor"
        found = {p.parent.parent.name for p in icons.glob("*/mimetypes/text-x-scepter.*")}
        sizes = {f"{n}x{n}" for n in (16, 22, 24, 32, 48, 64, 128, 256)}
        check("with an icon of every size", found == sizes | {"scalable"}, found)


def test_foreign_type(c: Computer, archive: Path) -> None:
    """Somebody else has .scep files: they keep them."""
    option = ("-NoPath", "-Archive", str(archive))
    set_class(c, ".scep", "Other.Program")
    r = c.install(*option, SCEPTER_FETCH="0")
    mine = class_value(c, ".scep") == "Other.Program" and "belong to another" in r.stdout
    check("files of another program stay with it", mine, r.stdout)
    c.uninstall("-KeepData")
    check("also after removing Scepter", class_value(c, ".scep") == "Other.Program")
    set_class(c, ".scep", None)

    # Windows has made a type of its own, because somebody has chosen a program with "Open with".
    auto, chosen = "scep_auto_file", str(Path(os.environ["SystemRoot"], "System32", "charmap.exe"))
    set_class(c, ".scep", auto)
    set_class(c, rf"{auto}\shell\open\command", f'"{chosen}" "%1"')
    # The folder can have two names: a short one with RUNNER~1, and the long one.
    c.install(*option, "-Dir", short_name(c.dir), SCEPTER_FETCH="0")
    opens = class_value(c, r"Scepter.SourceFile\shell\open\command") or ""
    ours = class_value(c, ".scep") == "Scepter.SourceFile"
    check("the program chosen with `Open with` stays the editor", ours and chosen in opens, opens)
    c.uninstall("-KeepData")
    check("and comes back after removing Scepter", class_value(c, ".scep") == auto)
    check("nothing else is left", class_value(c, "Scepter.SourceFile") is None)
    for name in (r"\shell\open\command", r"\shell\open", r"\shell", ""):
        set_class(c, auto + name, None)
    set_class(c, ".scep", None)

    # The extension of VS Code has set an editor and an icon: an update leaves them alone, and so
    # does the uninstaller.
    kind = "Scepter.SourceFile"
    editor = str(Path(os.environ["SystemRoot"], "System32", "charmap.exe"))
    icon = str(ROOT / "assets" / "brand" / "favicon.ico")
    set_class(c, ".scep", kind)
    set_class(c, rf"{kind}\DefaultIcon", icon)
    set_class(c, rf"{kind}\shell\open\command", f'"{editor}" "%1"')
    c.install(*option, SCEPTER_FETCH="0")
    kept = class_value(c, rf"{kind}\DefaultIcon") == icon
    kept = kept and editor in (class_value(c, rf"{kind}\shell\open\command") or "")
    check("the choice of the extension stays", kept)
    c.uninstall("-KeepData")
    kept = class_value(c, rf"{kind}\DefaultIcon") == icon and class_value(c, ".scep") == kind
    run = class_value(c, rf"{kind}\shell\run\command")
    check("also after removing Scepter, without what would lead nowhere", kept and run is None, run)
    for name in (r"shell\open\command", r"shell\open", "shell", "DefaultIcon"):
        set_class(c, rf"{kind}\{name}", None)
    set_class(c, kind, None)
    set_class(c, ".scep", None)


def test_older_program(c: Computer, archive: Path) -> None:
    """The script comes from the main branch and the program from the last release, which can be
    older and not know `--pause`: *Run with Scepter* must not use an option that is not there."""
    old = c.home / "temp" / "older.zip"
    # In place of the compiler: a program of Windows that knows `--version`, and no `--pause`.
    other = Path(os.environ["SystemRoot"], "System32", "curl.exe").read_bytes()
    with zipfile.ZipFile(archive) as have, zipfile.ZipFile(old, "w", zipfile.ZIP_STORED) as made:
        for item in have.infolist():
            ours = item.filename.endswith("bin/scepter.exe")
            made.writestr(item, other if ours else have.read(item))
    c.install("-NoPath", "-Archive", str(old), SCEPTER_FETCH="0")
    run = class_value(c, r"Scepter.SourceFile\shell\run\command") or ""
    check("an older program gets no option it does not know", "--pause" not in run, run)
    check("and its window stays open too", "cmd.exe" in run and "& pause" in run, run)
    c.uninstall("-KeepData")
    old.unlink()


def short_name(folder: Path) -> str:
    """`C:\\Users\\RUNNER~1` for `C:\\Users\\runneradmin`, if the drive has such names."""
    import ctypes

    folder.mkdir(parents=True, exist_ok=True)
    text = ctypes.create_unicode_buffer(1000)
    done = ctypes.windll.kernel32.GetShortPathNameW(str(folder), text, len(text))
    return text.value if done else str(folder)


def entries() -> int:
    """How often the folder is in PATH, under whatever name."""
    ends = (
        x.rstrip("\\").lower().endswith(r"\programs\scepter\bin") for x in user_path().split(";")
    )
    return sum(ends)


def in_apps() -> bool:
    import winreg

    name = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Scepter"
    try:
        winreg.CloseKey(winreg.OpenKey(winreg.HKEY_CURRENT_USER, name))
    except OSError:
        return False
    return True


def check(what: str, fine: bool, said: object = "") -> None:
    print(f"  {'ok  ' if fine else 'FAIL'} {what}", flush=True)
    if not fine:
        raise SystemExit(str(said))


def timed(what: str, do: Callable[[], object]) -> None:
    start = time.perf_counter()
    do()
    print(f"  time: {what}: {time.perf_counter() - start:.1f} s", flush=True)


def files_in(folder: Path) -> dict[str, bytes]:
    found = (p for p in folder.rglob("*") if p.is_file())
    return {p.relative_to(folder).as_posix(): p.read_bytes() for p in found}


def fetch_zig(to: Path) -> None:
    """The archive for this system, from where Scepter takes it."""
    text = (ROOT / "compiler/scepter-driver/src/toolchain.rs").read_text(encoding="utf-8")
    found = re.search(r'VERSION: &str = "([^"]+)"', text)
    assert found
    arm = platform.machine().lower() in ("arm64", "aarch64")
    system = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
    end = "zip" if WINDOWS else "tar.xz"
    name = f"zig-{'aarch64' if arm else 'x86_64'}-{system}-{found[1]}.{end}"
    url = f"https://ziglang.org/download/{found[1]}/{name}"
    subprocess.run(["curl", "-fsSL", "--retry", "5", "-o", str(to / name), url], check=True)


def test_start_files(c: Computer, archive: Path) -> None:
    """Linux and macOS: the line in the start files of the shell belongs to one installation."""
    home = c.home / "temp" / "somebody"
    home.mkdir()
    mine = 'alias s="scepter run" # scepter\n'
    (home / ".profile").write_text(mine, encoding="ascii")
    (home / ".bashrc").write_text(mine, encoding="ascii")
    (home / ".zshrc").write_text(mine, encoding="ascii")
    (home / ".zshrc").chmod(0o444)
    env = {"HOME": str(home), "SCEPTER_FETCH": "0", "XDG_CACHE_HOME": "."}
    (c.home / "temp" / "scepter").mkdir()
    (c.home / "temp" / "scepter" / "photo.jpg").write_text("a", encoding="ascii")
    one, two = home / "one", home / "two"
    for folder in (one, two):
        r = c.install("--archive", str(archive), "--dir", str(folder), **env)
        if os.geteuid() != 0:
            check("a file that cannot be changed is no end", "yourself" in r.stdout, r)
    profile = (home / ".profile").read_text(encoding="utf-8")
    check("each has a line", str(one) in profile and str(two) in profile, profile)
    c.uninstall(folder=one, **env)
    profile = (home / ".profile").read_text(encoding="utf-8")
    check("only its own line goes", str(one) not in profile and str(two) in profile, profile)
    check("a line of the user stays", mine in profile, profile)
    shutil.rmtree(two)
    r = c.run("sh", "-c", '. "$HOME/.profile"; echo on', **env)
    check("a folder that is gone is no error", r.stdout == "on\n" and not r.stderr, r)
    photo = c.home / "temp" / "scepter" / "photo.jpg"
    check("XDG_CACHE_HOME=. deletes nothing here", photo.exists())
    r = c.install("--archive", str(archive), "--dir", str(home / "a$b"), ok=False, **env)
    check("no folder that the shell would read", "cannot be on PATH" in r.stderr, r)
    shutil.rmtree(photo.parent)
    shutil.rmtree(home)


def test_foreign_mime(c: Computer, archive: Path) -> None:
    """Linux: the type of files of somebody else stays, and a half installation is taken away."""
    home = c.home / "temp" / "type"
    data = home / ".local" / "share"
    package = data / "mime" / "packages" / "scepter.xml"
    package.parent.mkdir(parents=True)
    package.write_text("<somebody-else/>\n", encoding="ascii")
    env = {"HOME": str(home), "XDG_DATA_HOME": str(data), "SCEPTER_FETCH": "0"}
    folder = home / "one"
    options = ("--archive", str(archive), "--dir", str(folder))  # with --no-path there is no type
    c.install(*options, **env)
    c.uninstall(folder=folder, **env)
    kept = package.read_text(encoding="ascii") == "<somebody-else/>\n"
    check("a type file of somebody else stays", kept)
    package.unlink()
    # A file stands where the folder of the icons should be.
    icons = data / "icons" / "hicolor"
    icons.mkdir(parents=True, exist_ok=True)
    (icons / "scalable").write_text("", encoding="ascii")
    c.install(*options, **env)
    check("the type is there without all of its icons", package.exists())
    c.uninstall(folder=folder, **env)
    left = [p for p in data.rglob("*scepter*") if p.is_file()]
    check("and goes with the program", not left, left)
    shutil.rmtree(home)


def test_other_files(c: Computer, archive: Path) -> None:
    """What is not of Scepter stays, whatever folder somebody names."""
    quiet = "-NoPath" if WINDOWS else "--no-path"
    word, place = ("-Archive", "-Dir") if WINDOWS else ("--archive", "--dir")
    options = (quiet, word, str(archive), place)
    photos = c.home / "my photos"
    (photos / "bin").mkdir(parents=True)
    (photos / "a.jpg").write_text("a", encoding="ascii")
    (photos / "bin" / "b.jpg").write_text("b", encoding="ascii")
    before = files_in(photos)
    r = c.install(*options, str(photos), ok=False, SCEPTER_FETCH="0")
    check("a folder with other things is refused", "other things" in r.stdout + r.stderr, r)
    check("and stays as it was", files_in(photos) == before, files_in(photos))
    shutil.rmtree(photos)
    if WINDOWS:
        r = c.install(*options, c.home.drive + "\\", ok=False, SCEPTER_FETCH="0")
        check("a whole drive is refused", "whole drive" in r.stdout + r.stderr, r)

    # Named from the current folder, as somebody types it.
    tools = c.home / "temp" / "my tools" / "scepter"
    r = c.install(*options, str(Path("my tools", "scepter")), SCEPTER_FETCH="0")
    said = r.stdout + r.stderr
    check("SCEPTER_FETCH=0 fetches nothing", "forbids" in said and "is fetched" not in said, said)
    fetched = [p for p in c.home.rglob("zig-*") if "programs" not in p.parts]
    check("really nothing", not fetched, fetched)
    names = {*files_in(tools)} - {"env", "path.txt"}
    listed = {*(tools / "files.txt").read_text(encoding="ascii").splitlines()[1:], "files.txt"}
    check("the list has every file", names == listed, names ^ listed)
    (tools / "bin" / "notes.txt").write_text("mine", encoding="ascii")
    (tools / "old.txt").write_text("of an older version", encoding="ascii")
    with (tools / "files.txt").open("a", encoding="ascii", newline="\n") as f:
        f.write("old.txt\n../../../temp/work\n")
    c.install(*options, str(tools), SCEPTER_FETCH="0")
    check("an update removes what is not needed any more", not (tools / "old.txt").exists())
    check("and nothing else", (tools / "bin" / "notes.txt").exists())
    c.uninstall(folder=tools)
    check("so does the uninstaller", files_in(tools) == {"bin/notes.txt": b"mine"}, files_in(tools))
    shutil.rmtree(tools.parent)


def test(c: Computer, version: str, archive: Path, zig: Path, settings: bool) -> None:
    options = [] if settings else ["-NoPath" if WINDOWS else "--no-path"]
    word = "-Version" if WINDOWS else "--version"
    work = c.home / "temp" / "work"
    work.mkdir()
    (work / "hello.scep").write_text(HELLO, encoding="utf-8")

    # A download that is not what was published
    sums = archive.with_name(archive.name + ".sha256")
    right = sums.read_text(encoding="ascii")
    sums.write_text("0" * 64 + right[64:], encoding="ascii")
    r = c.install(*options, word, version, ok=False)
    sums.write_text(right, encoding="ascii")
    said = r.stdout + r.stderr
    check("a wrong checksum installs nothing", "not what was published" in said, said)
    check("and leaves nothing", not c.dir.exists())

    test_other_files(c, archive)
    if not WINDOWS:
        test_start_files(c, archive)
        if sys.platform == "linux":
            test_foreign_mime(c, archive)
    else:
        test_foreign_type(c, archive)
        test_older_program(c, archive)

    before = user_path() if WINDOWS and settings else ""
    starts = [] if WINDOWS else [c.home / ".bashrc", c.home / ".bash_profile"]
    for file in starts:
        file.write_text("export MINE=1\n", encoding="ascii")
    # Windows has a short name for many folders, and may give one of them to programs.
    short = {"LOCALAPPDATA": short_name(c.home / "AppData" / "Local")} if WINDOWS else {}
    timed("installing, with the C compiler", lambda: c.install(*options, word, version, **short))
    r = c.scepter("--version")
    check("the program starts", r.stdout.startswith("scepter "), r.stdout)
    if settings or WINDOWS:
        test_file_type(c)
    timed("the first program", lambda: c.scepter("run", work / "hello.scep"))
    timed("the same again", lambda: c.scepter("run", work / "hello.scep"))
    r = c.scepter("run", work / "hello.scep", SCEPTER_FETCH="0")
    check("it says hello", r.stdout.strip() == "Hello, world!", r.stdout + r.stderr)
    folder = c.home / "AppData/Local/Scepter/cache" if WINDOWS else c.home
    programs = [p for p in folder.rglob(f"prog{EXE}") if p.is_file()]
    texts = [p.read_bytes() for p in programs]
    own = rb"[\\/][0-9a-f]{16}[\\/]\d+-\d+"  # the folder of a compiler that has ended
    fine = [b"prog.c" in t and not re.search(own, t) for t in texts]
    if WINDOWS:  # where Scepter links with zig in its own way
        check("a debugger finds the source", bool(fine) and all(fine), programs)
    names = [p.name for p in work.iterdir()]
    check("nothing else is next to the source", names == ["hello.scep"], names)
    tensors = ROOT / "tests" / "native" / "04_tensors.scep"
    timed("a program with tensors, --release", lambda: c.scepter("run", "--release", tensors))
    doctor = json.loads(c.scepter("doctor", "--json", SCEPTER_FETCH="0").stdout)
    states = {x["id"]: x["state"] for x in doctor["checks"]}
    check("the doctor finds a compiler", states["compiler"] == "good", doctor)

    if settings and WINDOWS:
        check("it is on PATH", entries() == 1, user_path())
        check("the rest of PATH is as before", user_path().startswith(before), user_path())
        check("it is in Settings > Apps", in_apps())
    elif settings:
        r = c.run("sh", "-c", '. "$HOME/.profile"; command -v scepter')
        check("a new shell finds it", r.stdout.strip() == str(c.dir / "bin" / "scepter"), r.stdout)
        for file in starts:
            text = file.read_text(encoding="utf-8")
            check(f"{file.name} has it once", text.count("# scepter\n") == 1, text)

    # An update, while the language server of an editor runs
    server = subprocess.Popen(
        [c.dir / "bin" / f"scepter-lsp{EXE}"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL
    )
    c.install(*options, word, version)
    check("an update while the language server runs", server.poll() is None)
    c.scepter("run", work / "hello.scep")
    if settings and WINDOWS:
        check("PATH has it once", entries() == 1, user_path())
    if WINDOWS:
        # Its file cannot be deleted now, and half an uninstallation would be worse than none.
        have = files_in(c.dir)
        r = c.uninstall(ok=False)
        check("no uninstallation while it runs", "in use" in r.stdout, r)
        check("and everything is still there", files_in(c.dir) == have)
        check("also the C compiler", bool([*c.home.glob("AppData/Local/Scepter/toolchain/zig*")]))
    server.communicate()  # the end of its input
    server.wait()

    # From files, without internet and without anything from before
    home = c.scepter("doctor", "--json", SCEPTER_FETCH="0")
    compiler = next(x for x in json.loads(home.stdout)["checks"] if x["id"] == "compiler")
    toolchain = Path(compiler["said"].rpartition("(")[2].rstrip(")")).parent.parent
    check("its place is known", toolchain.name == "toolchain", compiler)
    remove(toolchain)
    none = {"SCEPTER_ZIG_URL": "http://127.0.0.1:9", "SCEPTER_RELEASES": "http://127.0.0.1:9"}
    none |= {"HTTPS_PROXY": "http://127.0.0.1:9", "https_proxy": "http://127.0.0.1:9"}
    words = ("-Archive", "-Toolchain") if WINDOWS else ("--archive", "--toolchain")
    c.install(*options, words[0], str(archive), words[1], str(zig), **none)
    (work / "hello.scep").write_text(HELLO.replace("world", "files"), encoding="utf-8")
    r = c.scepter("run", work / "hello.scep", **none)
    check("from files, without internet", r.stdout.strip() == "Hello, files!", r)

    # A virus scanner has taken something away: the doctor sees it, and says what helps
    shutil.rmtree(next(toolchain.glob("zig-*")) / "lib" / "include")
    r = c.scepter("doctor", ok=False, SCEPTER_FETCH="0")
    check("a damaged C compiler is found", "toolchain install --again" in r.stdout, r)
    c.scepter("toolchain", "install", "--again")
    r = c.scepter("doctor", SCEPTER_FETCH="0")
    check("and repaired", "was built and run" in r.stdout, r)

    c.uninstall()
    check("it is gone", not c.dir.exists(), list(c.dir.rglob("*")) if c.dir.exists() else "")
    if WINDOWS:
        left_over = [n for n in (".scep", "Scepter.SourceFile") if class_value(c, n) is not None]
        check("the Explorer has forgotten .scep", not left_over, left_over)
    if settings and WINDOWS:
        check("PATH is as before", user_path().strip(";") == before.strip(";"), user_path())
        check("it is not in Settings > Apps", not in_apps())
    for file in starts:
        text = file.read_text(encoding="utf-8")
        check(f"{file.name} is as before", text.strip() == "export MINE=1", text)
    ours = ("programs", "temp")
    left = [
        # In this order: some programs of a Mac may not even be looked at.
        p
        for p in c.home.rglob("*")
        if p.relative_to(c.home).parts[0] not in ours and p.is_file()
    ]
    # The start files were made by us if they were not there, and are empty now.
    left = [p for p in left if p.read_text(errors="replace").strip()]
    # Windows and PowerShell keep things of their own in a home folder.
    ours = ("scepter", "zig")
    left = [p for p in left if any(o in str(p.relative_to(c.home)).lower() for o in ours)]
    check("nothing of it is left in the home folder", not left, left)
    check("the work is still there", (work / "hello.scep").exists())


def remove(folder: Path) -> None:
    def again(do: Callable[..., object], path: str, _: object) -> None:
        os.chmod(path, stat.S_IWRITE)
        do(path)

    shutil.rmtree(folder, onexc=again)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--dist", type=Path, required=True)
    ap.add_argument("--zig", type=Path, help="a folder with the archive of zig")
    ap.add_argument("--settings", action="store_true")
    args = ap.parse_args()
    mark = "windows" if WINDOWS else "macos" if sys.platform == "darwin" else "linux"
    arm = os.uname().machine in ("arm64", "aarch64") if not WINDOWS else False
    name = f"-{mark}-{'arm64' if arm else 'x64'}."
    found = [p for p in args.dist.iterdir() if name in p.name and not p.name.endswith(".sha256")]
    if len(found) != 1:
        raise SystemExit(f"{len(found)} archives with {name} in {args.dist}")
    version = found[0].name.removeprefix("scepter-").split(name)[0]
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t:
        # A user with a blank and an umlaut in the name, and the files as GitHub has them.
        home, releases = Path(t) / "Ann Bäcker", Path(t) / "releases"
        (releases / f"v{version}").mkdir(parents=True)
        for p in (found[0], found[0].with_name(found[0].name + ".sha256")):
            shutil.copy(p, releases / f"v{version}")
        archive = releases / f"v{version}" / found[0].name
        folder = args.zig
        if folder is None:
            folder = Path(t) / "zig"
            folder.mkdir()
            fetch_zig(folder)
        zig = next(folder.resolve().glob("zig-*"))
        test(Computer(home, releases, zig.parent), version, archive, zig, args.settings)
        remove(home)
        if WINDOWS:
            import winreg

            with contextlib.suppress(OSError):
                winreg.DeleteKey(
                    winreg.HKEY_CURRENT_USER, rf"Software\ScepterInstallTest{os.getpid()}"
                )
    print("install_test: all passed")


if __name__ == "__main__":
    main()
