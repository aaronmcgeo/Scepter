# Installing Scepter

One line, for your user only. It needs neither Rust nor a C compiler nor an administrator.

**Windows** (x64), in PowerShell:

```powershell
irm https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.ps1 | iex
```

**Linux** (x64, arm64) and **macOS** (Apple silicon, Intel):

```sh
curl -fsSL https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.sh | sh
```

Then, in a new terminal:

```sh
scepter run hello.scep
scepter doctor          # is everything there?
```

In VS Code the extension offers the same with a button (*Scepter: Install or Update the Compiler*).

## What it does

| | Windows | Linux, macOS |
| --- | --- | --- |
| 1. Downloads the newest release from GitHub (about 10 MB) and compares its SHA-256 with the published one | | |
| 2. Unpacks it | `%LOCALAPPDATA%\Programs\Scepter` | `~/.scepter` |
| 3. Adds its folder `bin` to `PATH` | of your user | with one line in `~/.profile`, and in `~/.bash_profile`, `~/.bashrc` and `~/.zshrc` if they are there |
| 4. Fetches a C compiler, if there is no clang or gcc that works | `%LOCALAPPDATA%\Scepter\toolchain` | `~/.local/share/scepter/toolchain`, on a Mac `~/Library/Application Support/Scepter/toolchain` |
| 5. Adds an entry to *Settings > Apps* | yes | |
| 6. Gives `.scep` files a name and an icon | "Scepter Source File"; a double click opens the editor, and the right mouse button has *Run with Scepter* | on Linux, as a kind of text (`text/x-scepter`, in `~/.local/share`) |

Scepter turns your program into C and needs a compiler for that. If there is none, it uses [zig](https://ziglang.org), which has clang and everything that belongs to it in one
download of 50 to 100 MB. That happens once, with a checksum that is part of Scepter. You never need Visual Studio. On Windows, gcc, the clang of LLVM (with Visual Studio), clang-cl and zig are tested before every release. `SCEPTER_CC` chooses another compiler, and `SCEPTER_FETCH=0` forbids Scepter to
fetch anything.

A double click never runs a `.scep` file, because it could come from anywhere. If the files belong to another program already, they stay with it.

Run the same line again to **update**.

## Look at it first

It is wise not to run a script from the internet without a look:

```powershell
irm https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.ps1 -OutFile install.ps1
notepad install.ps1
powershell -ExecutionPolicy Bypass -File install.ps1
```

```sh
curl -fsSLO https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.sh
less install.sh
sh install.sh
```

Both only do something in their last line, so half a download does nothing.

## Options

| | Windows (`-File install.ps1 ...`) | Linux, macOS (`sh install.sh ...`) |
| --- | --- | --- |
| another version | `-Version 0.6.1` | `--version 0.6.1` |
| from a file | `-Archive scepter-0.6.1-windows-x64.zip` | `--archive scepter-0.6.1-linux-x64.tar.gz` |
| the C compiler from a file | `-Toolchain zig-x86_64-windows-0.17.1.zip` | `--toolchain zig-x86_64-linux-0.17.1.tar.xz` |
| another folder: a new or an empty one | `-Dir D:\Scepter` | `--dir ~/tools/scepter` |
| leave the settings alone | `-NoPath` | `--no-path` |

With the one line, the version can be a variable: `$env:SCEPTER_VERSION = "0.6.1"` before it, or `SCEPTER_VERSION=0.6.1` in front of `sh`.

### Without internet

On a computer with internet, download two files: the archive of Scepter from the [releases](https://github.com/aaronmcgeo/Scepter/releases), and
[zig 0.17.1](https://ziglang.org/download/) for the same system. Take them and the script to the other computer and use the options above. After that, nothing needs the
internet any more. Later the second file also works with `scepter toolchain install --archive <file>`. If files of the C compiler
are missing (a virus scanner?), `scepter toolchain install --again` fetches it once more.

### Behind a proxy

Set `HTTPS_PROXY` before the installation. On Windows, `curl.exe` of the system does the downloads, so it knows the certificates of your company. If zig is blocked, somebody can put a copy
somewhere and set `SCEPTER_ZIG_URL` to that address; the checksum stays the same. If there is a clang or gcc, nothing is fetched at all.

## Removing it

```powershell
powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\Scepter\uninstall.ps1"
```

or *Settings > Apps > Scepter*. On Linux and macOS: `~/.scepter/uninstall.sh`. This removes the programs, the entry in `PATH`, the type of `.scep` files, the C compiler that was fetched, and the cache of finished
builds. With `-KeepData` (`--keep-data`) the last two stay. Only the files in the list of the package (`files.txt`) are deleted, so what you have put next to them stays, and your own programs too.

## From source

With [Rust](https://rustup.rs):

```sh
git clone https://github.com/aaronmcgeo/Scepter
cd Scepter
cargo install --path compiler/scepter-driver   # scepter
cargo install --path compiler/scepter-lsp      # scepter-lsp, for editors
```

A C compiler is fetched here too if there is none. On Windows, the first program that is linked with zig takes a minute then: the packages bring libraries along that zig has to build otherwise
(`tools/link_set.py`).

## How it is tested

`python tools/install_test.py` installs a package in a new home folder, in which no compiler can be found: a wrong checksum, a folder that has other files in it, the first program, a program with tensors, an update while an editor is
open, an installation from files, and removing it. For every release this happens on a machine of each of the five systems (`.github/workflows/release.yml`), and after publishing the one line is run on Windows, Linux and macOS.
