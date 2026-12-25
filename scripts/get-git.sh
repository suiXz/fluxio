#!/usr/bin/env bash
# Downloads and checks the git and the Git LFS put in the app: get-git.sh <macOS-arm64|ubuntu-x64> <folder>.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/git.env
source packaging/git.env
system="$1"
folder="$2"
expected="SHA256_${system//-/_}"
archive="dugite-native-v$GIT_VERSION-${BUILD_COMMIT:0:7}-$system.tar.gz"
kept="target/downloads/$archive"

check() {
    echo "${!expected}  $1" | shasum -a 256 --check --status
}

if ! { [ -f "$kept" ] && check "$kept"; }; then
    mkdir -p "$(dirname "$kept")"
    curl --fail --silent --show-error --location --retry 3 --output "$kept" \
        "https://github.com/desktop/dugite-native/releases/download/$BUILD_TAG/$archive"
    if ! check "$kept"; then
        rm -f "$kept"
        echo "$archive is not the expected file" >&2
        exit 1
    fi
fi

rm -rf "$folder"
mkdir -p "$folder"
tar -xzf "$kept" -C "$folder"

# Only what acts on repositories: no server, no credential manager.
core="$folder/libexec/git-core"
rm -rf "$folder/etc" "$folder/share/bash-completion" "$folder/share/gitweb" "$folder/share/locale" \
    "$folder/share/perl5"
find "$core" -mindepth 1 -maxdepth 1 -type d ! -name mergetools -exec rm -r {} +
# Apart: it is only used when the user has none.
mkdir "$folder/lfs"
mv "$core/git-lfs" "$folder/lfs/git-lfs"
find "$core" -maxdepth 1 -type f | while read -r file; do
    case "$(basename "$file")" in
    git | git-remote-http | git-sh-i18n--envsubst) ;;
    git-credential-manager*) rm "$file" ;;
    git-*)
        # The scripts stay.
        if ! grep -Iq . "$file"; then rm "$file"; fi
        ;;
    *) rm "$file" ;;
    esac
done
rm -r "$folder/bin"
mkdir "$folder/bin"
ln -s ../libexec/git-core/git "$folder/bin/git"
