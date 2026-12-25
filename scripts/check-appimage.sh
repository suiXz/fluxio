#!/usr/bin/env bash
# Checks an AppImage as its user gets it (Linux only, under X11): check-appimage.sh <file>.
set -euo pipefail
image="$(readlink -f "$1")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
(cd "$(dirname "$image")" && sha256sum --check --quiet "$(basename "$image").sha256")

mkdir "$work/home"
cd "$work"
"$image" --appimage-extract >/dev/null
content="$work/squashfs-root"
test -s "$content/usr/share/licenses/fluxio/licenses.txt"

# Outside of the file, only the C library and the base of X11: every desktop has them.
needed="$(readelf --dynamic "$content/usr/bin/fluxio" "$content"/usr/lib/* | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | sort -u)"
for library in $needed; do
    case "$library" in
        libc.so.6 | libm.so.6 | libgcc_s.so.1 | ld-linux-x86-64.so.2 | libxcb.so.1) ;;
        *) if [ ! -f "$content/usr/lib/$library" ]; then
            echo "the app needs $library, which not every desktop has" >&2
            exit 1
        fi ;;
    esac
done

# The app opens its window: without a screen it would stay there and show nothing.
HOME="$work/home" "$image" &
app=$!
until xwininfo -root -tree | grep '"Fluxio"' >/dev/null; do
    if [ "$SECONDS" -gt 60 ] || ! kill -0 "$app"; then
        echo "the app opened no window" >&2
        kill "$app" || true
        exit 1
    fi
    sleep 0.5
done
kill "$app"
wait "$app" || true
