#!/bin/sh
# Installs Scepter for the current user, without root:
#
#     curl -fsSL https://raw.githubusercontent.com/aaronmcgeo/Scepter/main/install/install.sh | sh
#
# What it does: downloads the newest release from GitHub, compares its SHA-256 with the published one, unpacks it to
# ~/.scepter, adds ~/.scepter/bin to PATH in the start files of your shell, and fetches a C compiler if there is none.
# Run it again to update. ~/.scepter/uninstall.sh removes all of it. docs/install.md has more.
#
# With options:  curl -fsSL <this address> | sh -s -- --version 0.6.1
#   --version V    another release than the newest one (also: SCEPTER_VERSION)
#   --archive F    Scepter from a file that was downloaded already
#   --toolchain F  the C compiler from a file (the zig archive named in docs/install.md)
#   --dir D        another folder: a new one, an empty one, or one that has Scepter in it
#   --no-path      leave the start files of the shell and the types of files alone
set -eu

say() { printf '%s\n' "$*"; }
fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

fetch() { # address, file
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --retry 3 --connect-timeout 20 --speed-limit 1000 --speed-time 60 -o "$2" "$1" && return
    elif command -v wget >/dev/null 2>&1; then
        wget -q -O "$2" "$1" && return
    else
        fail "this needs curl or wget"
    fi
    fail "cannot download $1. Is there internet? Behind a proxy, set HTTPS_PROXY first."
}

newest() { # the page leads to its own address, which has the version in it
    page=https://github.com/aaronmcgeo/Scepter/releases/latest
    if command -v curl >/dev/null 2>&1; then
        address=$(curl -fsSL --connect-timeout 20 -o /dev/null -w '%{url_effective}' "$page") || fail "cannot reach GitHub"
    else
        address=$(wget -S -O /dev/null "$page" 2>&1 | sed -n 's/^ *[Ll]ocation: *\([^ ]*\).*/\1/p' | tail -n 1)
    fi
    case $address in
    */tag/v*) say "${address##*/tag/v}" ;;
    *) fail "GitHub did not say which release is the newest one ($address)" ;;
    esac
}

sum() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "this needs sha256sum or shasum, to compare what was downloaded with what was published"
    fi
}

system() {
    case $(uname -s) in
    Linux) os=linux ;;
    Darwin) os=macos ;;
    *) fail "there is no package for $(uname -s); on Windows use install.ps1" ;;
    esac
    case $(uname -m) in
    x86_64 | amd64) cpu=x64 ;;
    arm64 | aarch64) cpu=arm64 ;;
    *) fail "there is no package for $(uname -m) processors" ;;
    esac
    # A terminal that runs through Rosetta says x86_64 on a Mac with an ARM processor.
    if [ "$os" = macos ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then cpu=arm64; fi
    say "$os-$cpu"
}

# The files of a package, from its list: names in the folder and nothing else.
files_in() {
    if [ -f "$1/files.txt" ] && head -n 1 "$1/files.txt" | grep -q '^Scepter '; then
        sed 1d "$1/files.txt" | grep -E '^[A-Za-z0-9_-][A-Za-z0-9_.-]*(/[A-Za-z0-9_-][A-Za-z0-9_.-]*)*$' || true
    fi
}

add_line() { # start file: the line once. It does nothing when the folder is gone.
    if [ -f "$1" ] && grep -qxF "$line" "$1"; then return; fi
    if { printf '\n%s\n' "$line"; } 2>/dev/null >>"$1"; then
        say "Added $dir/bin to PATH in $1"
    else
        say "$1 cannot be changed. Add this line to it yourself:"
        say "    $line"
    fi
}

# Programs keep a list of the icons, if there is one, and look at the time of the folder otherwise.
new_icons() {
    if [ -f "$1/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t -f "$1" 2>/dev/null || true
    else
        touch "$1" 2>/dev/null || true
    fi
}

# What a .scep file is, for the desktop: a kind of text, so it opens in the editor. (No program that runs it with a double click:
# the file can come from anywhere.)
add_type() {
    data=${HOME:+$HOME/.local/share}
    case ${XDG_DATA_HOME:-} in /*) data=$XDG_DATA_HOME ;; esac
    [ -n "$data" ] && [ -f "$dir/share/scepter.xml" ] || return 0
    icons=$data/icons/hicolor
    # A file of this name that somebody else has written stays.
    if [ -f "$data/mime/packages/scepter.xml" ] && ! grep -q 'type="text/x-scepter"' "$data/mime/packages/scepter.xml"; then return 0; fi
    mkdir -p "$data/mime/packages" "$icons" 2>/dev/null || return 0
    cp "$dir/share/scepter.xml" "$data/mime/packages/scepter.xml" 2>/dev/null || return 0
    # The uninstaller takes away only what this installation has added, also if something below goes wrong.
    say "$data" >"$dir/share/registered"
    # Small sizes have a drawing of their own, so each size is a picture.
    for picture in "$dir"/share/icons/*; do
        name=${picture##*/}
        case $name in
        *.svg) to=$icons/scalable/mimetypes/text-x-scepter.svg ;;
        *) to=$icons/${name%.png}x${name%.png}/mimetypes/text-x-scepter.png ;;
        esac
        mkdir -p "${to%/*}" 2>/dev/null && cp "$picture" "$to" 2>/dev/null || continue
    done
    if command -v update-mime-database >/dev/null 2>&1; then update-mime-database "$data/mime" >/dev/null 2>&1 || true; fi
    new_icons "$icons"
}

main() {
    version=${SCEPTER_VERSION:-}
    archive=
    toolchain=
    dir=${HOME:+$HOME/.scepter}
    path=yes
    while [ $# -gt 0 ]; do
        case $1 in
        --version | --archive | --toolchain | --dir)
            [ $# -gt 1 ] && [ -n "$2" ] || fail "$1 needs a value"
            case $1 in
            --version) version=$2 ;;
            --archive) archive=$2 ;;
            --toolchain) toolchain=$2 ;;
            --dir) dir=$2 ;;
            esac
            shift 2
            ;;
        --no-path)
            path=no
            shift
            ;;
        *) fail "unknown option $1" ;;
        esac
    done
    [ -n "$dir" ] || fail "HOME is not set, so say where: --dir FOLDER"
    case $dir in
    /*) ;;
    *) dir=$(pwd)/$dir ;;
    esac
    # It becomes a part of PATH and of a line for the shell.
    case $dir in
    *[\"\$\`\\:]* | *"
"*) fail "a folder with one of \" \$ \` \\ : in its name cannot be on PATH. Choose another one: --dir FOLDER" ;;
    esac
    before=$(files_in "$dir")
    if [ -z "$before" ] && [ -e "$dir" ] && [ -n "$(ls -A "$dir" 2>/dev/null || echo unreadable)" ]; then
        fail "$dir has other things in it. Nothing was installed. Choose a new folder, for example $dir/scepter"
    fi
    # Another place with the same files, for tests and for companies.
    releases=${SCEPTER_RELEASES:-https://github.com/aaronmcgeo/Scepter/releases/download}
    started=$(date +%s)
    temp=$(mktemp -d)
    trap 'rm -rf "$temp"' EXIT
    trap 'exit 130' INT TERM HUP

    if [ -n "$archive" ]; then
        say "Installing from $archive"
    else
        [ -n "$version" ] || version=$(newest)
        version=${version#v}
        case $version in
        *[!0-9A-Za-z.-]*) fail "$version is no version" ;;
        esac
        name=scepter-$version-$(system).tar.gz
        archive=$temp/$name
        say "Downloading Scepter $version ..."
        fetch "$releases/v$version/$name" "$archive"
        fetch "$releases/v$version/$name.sha256" "$archive.sha256"
        want=$(cut -d ' ' -f 1 "$archive.sha256")
        have=$(sum "$archive")
        [ "$want" = "$have" ] || fail "the download is not what was published (SHA-256 $have, and it should be $want). Nothing was installed."
    fi

    mkdir "$temp/new"
    tar -xzf "$archive" -C "$temp/new"
    top=$(find "$temp/new" -mindepth 1 -maxdepth 1 -type d | head -n 1)
    files=
    [ -z "$top" ] || files=$(files_in "$top")
    case "
$files
" in
    *"
bin/scepter
"*) ;;
    *) fail "$archive is no package of Scepter" ;;
    esac

    mkdir -p "$dir"
    dir=$(cd "$dir" && pwd)
    # First the list, with the old names too: whatever happens now, the uninstaller knows all files.
    {
        say "Scepter (being installed)"
        printf '%s\n%s\n' "$before" "$files" | grep . | sort -u
    } >"$temp/list"
    cp "$temp/list" "$dir/files.txt"
    # The names have no blanks (files_in). Each file gets its name in one step: a program that is running keeps the old one.
    for one in $files; do
        [ "$one" != files.txt ] || continue
        case $one in
        */*) mkdir -p "$dir/${one%/*}" ;;
        esac
        cp "$top/$one" "$dir/$one.new"
        mv -f "$dir/$one.new" "$dir/$one"
    done
    for one in $before; do
        case "
$files
" in
        *"
$one
"*) ;;
        *) rm -f "$dir/$one" ;;
        esac
    done
    cp "$top/files.txt" "$dir/files.txt"
    chmod 755 "$dir/bin/scepter" "$dir/bin/scepter-lsp" "$dir/uninstall.sh"
    said=$("$dir/bin/scepter" --version </dev/null) || fail "$dir/bin/scepter does not start"

    line="[ ! -r \"$dir/env\" ] || . \"$dir/env\" # scepter"
    {
        # The uninstaller looks for exactly this line.
        say "#:$line"
        printf 'case ":$PATH:" in *":%s/bin:"*) ;; *) export PATH="$PATH:%s/bin" ;; esac\n' "$dir" "$dir"
    } >"$dir/env"
    if [ "$path" = yes ] && [ -n "${HOME:-}" ]; then
        add_line "$HOME/.profile"
        # bash reads only the first of its own ones that is there.
        for file in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.bashrc" "$HOME/.zshrc"; do [ ! -f "$file" ] || add_line "$file"; done
        case ${SHELL:-} in
        */zsh) add_line "$HOME/.zshrc" ;;
        */fish)
            if mkdir -p "$HOME/.config/fish/conf.d" 2>/dev/null; then
                { printf 'fish_add_path --append "%s/bin"\n' "$dir"; } 2>/dev/null >"$HOME/.config/fish/conf.d/scepter.fish" ||
                    say "For fish: fish_add_path --append \"$dir/bin\""
            fi
            ;;
        esac
    fi

    [ "$path" != yes ] || add_type

    # A C compiler, if there is none that works. Without internet that can wait until the first program. (The input of this script
    # may be the script itself, so nobody else reads it.)
    if [ -n "$toolchain" ]; then
        "$dir/bin/scepter" toolchain install --archive "$toolchain" </dev/null || say "The C compiler is fetched with the first program instead."
    else
        "$dir/bin/scepter" toolchain install --if-needed </dev/null || say "The C compiler is fetched with the first program instead."
    fi

    say ""
    say "$said is installed in $dir ($(($(date +%s) - started)) seconds)."
    say ""
    say "Open a new terminal, or run this in the current one:"
    say "    . \"$dir/env\""
    say "Then try it:"
    say "    echo 'print(\"Hello, world!\")' > hello.scep"
    say "    scepter run hello.scep"
    say ""
    say "How does it go on?       scepter guide"
    say "Something does not work?  scepter doctor"
    say "Remove it again:         $dir/uninstall.sh"
}

# At the end, so that half a download of this script does nothing.
main "$@"
