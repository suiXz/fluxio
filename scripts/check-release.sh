#!/usr/bin/env bash
# Checks that every file gives the same version and that the site has its news, then writes its changelog entry:
# check-release.sh <notes>.
# Prints the version.
set -euo pipefail
cd "$(dirname "$0")/.."
notes="$1"

version="$(awk '/<key>CFBundleShortVersionString<\/key>/ { getline; gsub(/.*<string>|<\/string>.*/, ""); print }' packaging/Info.plist)"
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "packaging/Info.plist: '$version' is not a version" >&2
    exit 1
fi
for manifest in crates/*/Cargo.toml; do
    if ! grep -qxF "version = \"$version\"" "$manifest"; then
        echo "$manifest: not on version $version, the one of packaging/Info.plist" >&2
        exit 1
    fi
done

# From the title of the version to the next title, or to the links at the end.
awk -v title="## [$version] - " '
    index($0, title) == 1 { inside = 1; next }
    inside && (/^## \[/ || /^\[[^]]+\]: /) { exit }
    inside { print }
' CHANGELOG.md >"$notes"
if ! grep -q '[^[:space:]]' "$notes"; then
    echo "CHANGELOG.md: no entry for version $version" >&2
    exit 1
fi

# A fix has no news of its own: 1.0.1 is covered by 1.0.
for news in site/src/content/docs/whats-new.mdx site/src/content/docs/fr/whats-new.mdx; do
    if ! grep -qxF "## ${version%.*}" "$news"; then
        echo "$news: nothing about version ${version%.*}" >&2
        exit 1
    fi
    if old="$(grep -E '^## [0-9]' "$news" | grep -vE "^## ${version%%.*}\.")"; then
        echo "$news: only the news of ${version%%.*}.x stay, remove:" $old >&2
        exit 1
    fi
done

# Whoever reads the README of an old version finds the guide of that version.
if grep -oE 'suixz\.github\.io/fluxio/[^"]*' README.md | grep -vqE "/fluxio/${version%.*}/"; then
    echo "README.md: its links to the site must open the guide of ${version%.*}" >&2
    exit 1
fi

# The guide of each older version stays online.
while read -r _ old; do
    if [ "$old" != "${version%.*}" ] && ! grep -qF "\"$old\":" site/versions.json; then
        echo "site/versions.json: no commit for the guide of $old" >&2
        exit 1
    fi
done < <(grep -E '^## [0-9]' site/src/content/docs/whats-new.mdx)
echo "$version"
