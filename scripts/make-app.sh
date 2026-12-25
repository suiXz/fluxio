#!/usr/bin/env bash
# Puts Fluxio.app together (macOS only): make-app.sh <binary> <app> [licenses] [git].
set -euo pipefail
cd "$(dirname "$0")/.."
binary="$1"
app="$2"
licenses="${3:-}"
git="${4:-}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/fluxio.iconset"
install -m 755 "$binary" "$app/Contents/MacOS/fluxio"
install -m 644 packaging/Info.plist "$app/Contents/Info.plist"
install -m 755 scripts/fluxio "$app/Contents/Resources/fluxio"
if [ -n "$licenses" ]; then
    install -m 644 "$licenses" "$app/Contents/Resources/licenses.txt"
fi
if [ -n "$git" ]; then
    ditto "$git" "$app/Contents/Resources/git"
fi

for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z $size $size packaging/icon.png --out "$work/fluxio.iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $double $double packaging/icon.png --out "$work/fluxio.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$work/fluxio.iconset" -o "$app/Contents/Resources/fluxio.icns"

# An ad hoc signature, without an Apple account: macOS never runs an app whose signature is missing or broken.
codesign --force --sign - "$app"
codesign --verify --strict "$app"
