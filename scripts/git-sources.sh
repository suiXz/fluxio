#!/usr/bin/env bash
# Archives the source code of the git put in the app, as its license asks: git-sources.sh <folder>.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/git.env
source packaging/git.env
mkdir -p "$1"
folder="$(cd "$1" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# archive <name> <address> <tag> <commit>: a tag can move, not a commit.
archive() {
    git clone --quiet --bare --depth 1 --branch "$3" "$2" "$work/$1" 2>/dev/null
    if [ "$(git -C "$work/$1" rev-parse HEAD)" != "$4" ]; then
        echo "$3 of $2 is not the expected commit" >&2
        exit 1
    fi
    git -C "$work/$1" archive --prefix="$1/" --format=tar "$4" | gzip -9n >"$folder/$1-source.tar.gz"
}

archive "git-$GIT_VERSION" https://github.com/git/git "v$GIT_VERSION" "$GIT_COMMIT"
archive "dugite-native-${BUILD_TAG#v}" https://github.com/desktop/dugite-native "$BUILD_TAG" "$BUILD_COMMIT"
