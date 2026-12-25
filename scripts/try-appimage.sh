#!/usr/bin/env bash
# Checks an AppImage on another Linux, in a container (Docker): try-appimage.sh <file> <image>.
set -euo pipefail
cd "$(dirname "$0")/.."
image="$(realpath --relative-to . "$1")"
system="$2"

# What stands for a desktop: a screen, and what draws on it. The rest is for the check itself.
install='
if command -v apt-get >/dev/null; then
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
        binutils fuse3 mesa-vulkan-drivers x11-utils xauth xvfb >/dev/null
else
    dnf install -y -q binutils fuse3 gawk mesa-vulkan-drivers xwininfo xorg-x11-server-Xvfb
fi
# The app does not count on the fonts of the system.
rm -rf /usr/share/fonts'
# An AppImage opens its own content as a folder, which a container only allows with more rights.
docker run --rm --init --privileged -v "$PWD":/src:ro -w /src "$system" \
    bash -c "$install"' && xvfb-run --auto-servernum scripts/check-appimage.sh "$1"' check "$image"
