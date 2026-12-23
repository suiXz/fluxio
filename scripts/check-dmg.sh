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

# Only the libraries of macOS: anything else would be missing on another Mac.
binary="$work/Fluxio.app/Contents/MacOS/fluxio"
if otool -L "$binary" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/)'; then
    echo "the app needs the libraries above, which macOS does not have" >&2
    exit 1
fi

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
