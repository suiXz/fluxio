#!/usr/bin/env bash
# Builds the site as it goes online: this version at the root, and each one of versions.json in its own folder.
set -euo pipefail
cd "$(dirname "$0")/.."
site="$PWD"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

NEWEST="$(sed -n '/CFBundleShortVersionString/{n;s/.*<string>\([0-9]*\.[0-9]*\).*/\1/p;}' ../packaging/Info.plist)"
export NEWEST
npm run build

node -p 'Object.entries(require("./versions.json")).map((each) => each.join(" ")).join("\n")' >"$work/versions"
while read -r version commit; do
    if [ "$version" = "$NEWEST" ]; then continue; fi
    old="$work/$version"
    mkdir "$old"
    git -C .. archive "$commit" site docs/images packaging | tar -x -C "$old"
    # The old pages, with the list of versions of today.
    cp versions.json "$old/site/"
    cp src/components/{SiteTitle,Versions}.astro "$old/site/src/components/"
    # They live in their folder, and nobody edits them any more.
    grep -rlE '/fluxio' "$old/site/src" "$old/site/astro.config.mjs" |
        xargs perl -pi -e "s{(?<![\\w.])/fluxio(?=[/'])}{/fluxio/$version}g; s{^\\s*editLink:.*\\n}{}"
    (cd "$old/site" && npm ci && npm run build) </dev/null
    # Search engines only show the newest version.
    find "$old/site/dist" -name '*.html' -exec perl -pi -e 's{<head>}{<head><meta name="robots" content="noindex">}' {} +
    mv "$old/site/dist" "$site/dist/$version"
done <"$work/versions"
