#!/usr/bin/env bash
# Puts Fluxio in an AppImage (Linux only): make-appimage.sh <binary> <folder> [licenses]. Prints its path.
set -euo pipefail
cd "$(dirname "$0")/.."
binary="$1"
folder="$2"
licenses="${3:-}"
id=io.github.suixz.fluxio
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/fluxio-app/Cargo.toml)"
image="$folder/Fluxio-$version-x86_64.AppImage"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
app="$work/Fluxio.AppDir"

install -D -m 755 "$binary" "$app/usr/bin/fluxio"
strip "$app/usr/bin/fluxio"
install -m 755 packaging/linux/AppRun "$app/AppRun"
install -D -m 644 "packaging/linux/$id.desktop" "$app/usr/share/applications/$id.desktop"
echo "X-AppImage-Version=$version" >>"$app/usr/share/applications/$id.desktop"
icons=usr/share/icons/hicolor/256x256/apps
install -D -m 644 crates/fluxio-app/assets/icon.png "$app/$icons/$id.png"
# What shows or sorts AppImages looks for these here.
ln -s "usr/share/applications/$id.desktop" "$app/$id.desktop"
ln -s "$icons/$id.png" "$app/$id.png"
ln -s "$id.png" "$app/.DirIcon"

notices="$app/usr/share/licenses/fluxio/licenses.txt"
install -D -m 644 "${licenses:-/dev/null}" "$notices"
notice() {
    { printf '\n%s\n%s\n\n' "$(printf '=%.0s' {1..80})" "$1"; cat "$2"; } >>"$notices"
}
# The keyboard under X11, which not every desktop has. The three are made to work together.
for library in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    file="$(ldd "$binary" | awk -v name="$library" '$1 == name { print $3 }')"
    install -D -m 644 "$file" "$app/usr/lib/$library"
    package="$(dpkg-query --search "$(readlink -f "$file")" | cut -d: -f1)"
    notice "$library" "/usr/share/doc/$package/copyright"
done

# The start of every AppImage: it shows the rest of the file as a folder, and runs what is in it.
runtime=target/appimage-runtime-20251108
sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
if [ ! -f "$runtime" ] || ! echo "$sum  $runtime" | sha256sum --check --status; then
    mkdir -p target
    curl -fsSLo "$runtime" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
    echo "$sum  $runtime" | sha256sum --check --quiet
fi
notice "AppImage runtime" packaging/linux/runtime-license.txt

mksquashfs "$app" "$work/content" -quiet -no-progress -root-owned -no-xattrs -comp zstd -Xcompression-level 22 >&2
mkdir -p "$folder"
cat "$runtime" "$work/content" >"$image"
chmod 755 "$image"
(cd "$folder" && sha256sum "$(basename "$image")" >"$(basename "$image").sha256")
echo "$image"
