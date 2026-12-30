"""The part of CHANGELOG.md about one version, for its release.

    python tools/release_notes.py 0.6.0

A version that is not there (a release candidate, for example) gets the part "Unreleased".
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INSTALL = """
## Install

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.ps1 | iex
```

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.sh | sh
```

It needs neither Rust nor administrator rights. [More about it]({docs}/docs/install.md)
"""


def part(text: str, title: str) -> str | None:
    found = re.search(
        rf"^## \[{re.escape(title)}\][^\n]*\n(.*?)(?=^## \[|\Z)", text, re.MULTILINE | re.DOTALL
    )
    return found[1].strip() if found else None


def with_links(notes: str, docs: str) -> str:
    """Links and names of files in the changelog are meant from the top of the repository. What
    looks like a link in a piece of code, as `list[str](x)`, is none."""

    def whole(m: re.Match[str]) -> str:
        if m["link"]:
            return f"]({docs}/{m['link']})"
        return f"([{m['file']}]({docs}/{m['file']}))" if m["file"] else m[0]

    link = r"\]\((?!https?:)(?P<link>[^)]+)\)"
    return re.sub(rf"`[^`\n]*`|{link}|\((?P<file>docs/[\w/.-]+\.md)\)", whole, notes)


def main() -> None:
    version = sys.argv[1]
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    notes = part(text, version) or part(text, "Unreleased")
    if not notes:
        raise SystemExit(f"nothing about {version} in CHANGELOG.md")
    docs = f"https://github.com/aaronmcgeo/Scepter/blob/v{version}"
    notes = with_links(notes, docs)
    install = INSTALL
    if "-" in version:
        # `latest` is never a version for trying, so these lines name it.
        main = "aaronmcgeo/Scepter/main/install/"
        install = install.replace(main, f"aaronmcgeo/Scepter/v{version}/install/")
        install = install.replace("irm ", f'$env:SCEPTER_VERSION = "{version}"; irm ')
        install = install.replace("| sh\n", f"| sh -s -- --version {version}\n")
    text = f"{notes}{chr(10)}" + install.format(docs=docs)
    sys.stdout.buffer.write(text.encode())


if __name__ == "__main__":
    main()
