#!/usr/bin/env bash
# Puts Fluxio.app in a disk image (macOS only): make-dmg.sh <app> <folder>. Prints the path of the image.
set -euo pipefail
cd "$(dirname "$0")/.."
app="$1"
folder="$2"
version="$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")"
arch="$(lipo -archs "$app/Contents/MacOS/fluxio")"
dmg="$folder/Fluxio-$version-$arch.dmg"
tools="target/dmgbuild"

if [ ! -x "$tools/bin/dmgbuild" ]; then
    python3 -m venv "$tools"
    "$tools/bin/pip" install --quiet --disable-pip-version-check -r packaging/dmg-requirements.txt
fi
mkdir -p "$folder"
rm -f "$dmg"
python3 -I scripts/make-dmg-background.py target/dmg-background.png 1
python3 -I scripts/make-dmg-background.py target/dmg-background@2x.png 2
"$tools/bin/dmgbuild" -s packaging/dmg.py -D app="$app" -D background=target/dmg-background.png \
    "Fluxio $version" "$dmg" >&2
(cd "$folder" && shasum -a 256 "$(basename "$dmg")" >"$(basename "$dmg").sha256")
echo "$dmg"
