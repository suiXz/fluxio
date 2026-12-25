#!/usr/bin/env bash
# Checks a disk image as its user gets it (macOS only): check-dmg.sh <dmg>.
set -euo pipefail
dmg="$1"
work="$(mktemp -d)"
trap 'hdiutil detach -quiet "$work/volume" || true; rm -rf "$work"' EXIT

hdiutil verify -quiet "$dmg"
mkdir "$work/volume" "$work/home"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$work/volume" "$dmg"
[ "$(readlink "$work/volume/Applications")" = /Applications ]
ditto "$work/volume/Fluxio.app" "$work/Fluxio.app"
codesign --verify --strict "$work/Fluxio.app"
test -s "$work/Fluxio.app/Contents/Resources/licenses.txt"
"$(dirname "$0")/check-git.sh" "$work/Fluxio.app/Contents/Resources/git"

# Only the libraries of macOS: anything else would be missing on another Mac.
binary="$work/Fluxio.app/Contents/MacOS/fluxio"
git="$work/Fluxio.app/Contents/Resources/git"
core="$git/libexec/git-core"
for program in "$binary" "$core/git" "$core/git-remote-http" "$core/git-sh-i18n--envsubst" \
    "$git/lfs/git-lfs"; do
    codesign --verify "$program"
    if otool -L "$program" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/)'; then
        echo "$program needs the libraries above, which macOS does not have" >&2
        exit 1
    fi
done

# The app starts and stays open.
HOME="$work/home" "$binary" &
app=$!
sleep 5
if ! kill -0 "$app"; then
    echo "the app stopped by itself" >&2
    exit 1
fi
kill "$app"
wait "$app" || true
