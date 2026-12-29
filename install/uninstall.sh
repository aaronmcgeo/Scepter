#!/bin/sh
# Removes everything that install.sh added: the programs, the lines in the start files of the shell, the C compiler that Scepter
# fetched, and the cache of finished builds. Your own programs stay where they are, and so does every file that is not in the list
# of the package (files.txt).
#
#   --keep-data   leave the C compiler, the cache and the measurements of `scepter tune`
set -eu

dir=$(cd "$(dirname "$0")" && pwd)
keep=no
[ "${1:-}" != --keep-data ] || keep=yes
if [ ! -f "$dir/files.txt" ] || ! head -n 1 "$dir/files.txt" | grep -q '^Scepter '; then
    echo "There is no Scepter in $dir, so nothing was deleted."
    exit 1
fi
# Names in the folder and nothing else, so without blanks.
files=$(sed 1d "$dir/files.txt" | grep -E '^[A-Za-z0-9_-][A-Za-z0-9_.-]*(/[A-Za-z0-9_-][A-Za-z0-9_.-]*)*$' || true)

# The line that install.sh has put into the start files, exactly as it is there.
line=
[ ! -f "$dir/env" ] || line=$(sed -n '1s/^#://p' "$dir/env")
if [ -n "$line" ] && [ -n "${HOME:-}" ]; then
    for file in "$HOME/.profile" "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.bashrc" "$HOME/.zshrc"; do
        if [ -f "$file" ] && grep -qxF "$line" "$file"; then
            # Only if the rest could be read and written completely, it takes the place of the file. Written into the same file, so that
            # a link stays a link.
            rest=$file.scepter-rest
            code=0
            { grep -vxF "$line" "$file"; } 2>/dev/null >"$rest" || code=$?
            if [ "$code" -le 1 ] && [ -w "$file" ] && [ "$(grep -vcxF "$line" "$file")" = "$(grep -c '' "$rest")" ]; then
                cat "$rest" >"$file"
            else
                echo "Please remove this line from $file yourself:"
                echo "    $line"
            fi
            rm -f "$rest"
        fi
    done
    fish=$HOME/.config/fish/conf.d/scepter.fish
    if [ -f "$fish" ] && grep -qF "\"$dir/bin\"" "$fish"; then rm -f "$fish"; fi
fi

if [ "$keep" = no ]; then
    # As in the compiler: these variables count only if they are whole paths.
    cache=${HOME:+$HOME/.cache}
    data=${HOME:+$HOME/.local/share}
    case ${XDG_CACHE_HOME:-} in /*) cache=$XDG_CACHE_HOME ;; esac
    case ${XDG_DATA_HOME:-} in /*) data=$XDG_DATA_HOME ;; esac
    if [ "$(uname -s)" = Darwin ] && [ -n "${HOME:-}" ]; then
        rm -rf "$HOME/Library/Caches/Scepter" "$HOME/Library/Application Support/Scepter/toolchain"
        rmdir "$HOME/Library/Application Support/Scepter" 2>/dev/null || true
    fi
    [ -z "$cache" ] || rm -rf "$cache/scepter"
    if [ -n "$data" ]; then
        rm -rf "$data/scepter/toolchain"
        rmdir "$data/scepter" 2>/dev/null || true
    fi
fi

# The type of .scep files, if this installation has added it
if [ -f "$dir/share/registered" ]; then
    share=$(cat "$dir/share/registered")
    if [ -n "$share" ] && cmp -s "$dir/share/scepter.xml" "$share/mime/packages/scepter.xml"; then
        rm -f "$share/mime/packages/scepter.xml" "$share"/icons/hicolor/*/mimetypes/text-x-scepter.*
        if command -v update-mime-database >/dev/null 2>&1; then update-mime-database "$share/mime" >/dev/null 2>&1 || true; fi
        if [ -f "$share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1; then
            gtk-update-icon-cache -q -t -f "$share/icons/hicolor" 2>/dev/null || true
        fi
    fi
    rm -f "$dir/share/registered"
fi

# This script and the list are the last ones, so that everything can be done again until then.
for one in $files; do
    case $one in
    files.txt | uninstall.sh) ;;
    *) rm -f "$dir/$one" "$dir/$one.new" ;;
    esac
done
rm -f "$dir/env" "$dir/uninstall.sh" "$dir/files.txt"
# Only empty folders go like this.
for one in $files; do
    while [ "$one" != "${one%/*}" ]; do
        one=${one%/*}
        rmdir "$dir/$one" 2>/dev/null || true
    done
done
if rmdir "$dir" 2>/dev/null; then
    echo "Scepter is removed. Open a new terminal."
else
    echo "Scepter is removed. There are other files in $dir, and they are still there."
fi
