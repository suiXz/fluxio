#!/usr/bin/env bash
# Checks that the git of the app works alone: check-git.sh <folder>.
set -euo pipefail
folder="$(cd "$1" && pwd)"
source "$(dirname "$0")/../packaging/git.env"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

git() {
    env -i HOME="$work" PATH=/usr/bin:/bin GIT_CONFIG_NOSYSTEM=1 GIT_EXEC_PATH="$folder/libexec/git-core" \
        GIT_TEMPLATE_DIR="$folder/share/git-core/templates" "$folder/bin/git" "$@"
}

[ "$(git --version)" = "git version $GIT_VERSION" ]
git config --global user.name Test
git config --global user.email test@example.com
git init --quiet "$work/repo"
# A hook that calls git gets this one.
printf '#!/bin/sh\ngit --version >version\n' >"$work/repo/.git/hooks/pre-commit"
chmod +x "$work/repo/.git/hooks/pre-commit"
echo text >"$work/repo/file"
git -C "$work/repo" add file
git -C "$work/repo" commit --quiet --message "A commit"
[ "$(cat "$work/repo/version")" = "git version $GIT_VERSION" ]
git clone --quiet "file://$work/repo" "$work/clone"
[ "$(git -C "$work/clone" log --format=%s)" = "A commit" ]
# Commands that are scripts, and the one that talks to servers.
git -C "$work/clone" submodule status
said="$(git remote-http 2>&1 || true)"
[[ "$said" == *"usage: git remote-curl"* ]]
