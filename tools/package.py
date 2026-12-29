"""Puts a release for one system into an archive, as the installers in install/ expect it.

    python tools/package.py --system windows-x64 --bin target/release --out dist [--link FOLDER]

The archive has one folder with `bin/scepter`, `bin/scepter-lsp`, the license files and the
uninstaller, and for Windows `link/x86_64-windows-gnu` (tools/link_set.py). `files.txt` has the
names of all of them: the installers and the uninstallers touch nothing else. `share` has the icon
of .scep files, and for Linux their type. The standard library,
Orb and the runtime are inside of the program itself. Next to the archive there is a file with its
SHA-256. The programs are not compressed by UPX or the like: virus scanners do not trust that.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import re
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SYSTEMS = ("windows-x64", "linux-x64", "linux-arm64", "macos-arm64", "macos-x64")
TEXTS = ("LICENSE", "NOTICE", "README.md", "THIRD_PARTY_NOTICES.md")
# Always the same time, so that the same programs give the same archive.
TIME = (2026, 1, 1, 0, 0, 0)


def version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    found = re.search(r'^version = "([^"]+)"', text, re.MULTILINE)
    assert found
    return found[1]


def contents(
    system: str, number: str, binaries: Path, link: Path | None
) -> dict[str, tuple[bytes, bool]]:
    """Name in the archive: bytes, and whether it is a program."""
    windows = system.startswith("windows")
    end, script = (".exe", "uninstall.ps1") if windows else ("", "uninstall.sh")
    files = {
        f"bin/{name}{end}": ((binaries / f"{name}{end}").read_bytes(), True)
        for name in ("scepter", "scepter-lsp")
    }
    for name in TEXTS:
        files[name] = ((ROOT / name).read_bytes(), False)
    files[script] = ((ROOT / "install" / script).read_bytes(), not windows)
    # What a .scep file looks like
    brand = ROOT / "assets" / "brand"
    if windows:
        files["share/scep-file.ico"] = ((brand / "scep-file.ico").read_bytes(), False)
    elif system.startswith("linux"):
        files["share/icons/scalable.svg"] = ((brand / "scep-file.svg").read_bytes(), False)
        for size in (16, 22, 24, 32, 48, 64, 128, 256):
            picture = brand / "png" / f"scep-file-{size}.png"
            files[f"share/icons/{size}.png"] = (picture.read_bytes(), False)
        files["share/scepter.xml"] = ((ROOT / "install" / "scepter.xml").read_bytes(), False)
    if windows:
        if link is None:
            raise SystemExit("for Windows, --link is needed (tools/link_set.py)")
        for path in sorted(link.iterdir()):
            files[f"link/x86_64-windows-gnu/{path.name}"] = (path.read_bytes(), False)
    names = "".join(f"{name}\n" for name in sorted(files))
    if bad := [
        n for n in files if not re.fullmatch(r"[A-Za-z0-9_-][\w.-]*(/[A-Za-z0-9_-][\w.-]*)*", n)
    ]:
        raise SystemExit(f"the installers do not take these names: {bad}")
    files["files.txt"] = (f"Scepter {number} for {system}\n{names}".encode("ascii"), False)
    return files


def pack(files: dict[str, tuple[bytes, bool]], folder: str, archive: Path) -> None:
    if archive.suffix == ".zip":
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for name, (data, _) in files.items():
                info = zipfile.ZipInfo(f"{folder}/{name}", TIME)
                info.compress_type = zipfile.ZIP_DEFLATED
                z.writestr(info, data)
        return
    with (
        archive.open("wb") as f,
        gzip.GzipFile("", "wb", compresslevel=9, fileobj=f, mtime=0) as z,
        tarfile.open(fileobj=z, mode="w") as t,
    ):
        for name, (data, program) in files.items():
            info = tarfile.TarInfo(f"{folder}/{name}")
            info.size, info.mode = len(data), 0o755 if program else 0o644
            t.addfile(info, io.BytesIO(data))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--system", required=True, choices=SYSTEMS)
    ap.add_argument("--bin", required=True, type=Path)
    ap.add_argument("--link", type=Path)
    ap.add_argument("--out", type=Path, default=ROOT / "dist")
    ap.add_argument("--version", help="for the name; otherwise that of Cargo.toml")
    args = ap.parse_args()
    number = args.version or version()
    folder = f"scepter-{number}-{args.system}"
    args.out.mkdir(parents=True, exist_ok=True)
    archive = args.out / f"{folder}{'.zip' if args.system.startswith('windows') else '.tar.gz'}"
    pack(contents(args.system, number, args.bin, args.link), folder, archive)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    sums = archive.with_name(f"{archive.name}.sha256")
    sums.write_text(f"{digest}  {archive.name}\n", encoding="ascii", newline="\n")
    print(f"{archive} ({archive.stat().st_size / 1e6:.1f} MB)\n{digest}")


if __name__ == "__main__":
    main()
