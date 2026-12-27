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

# The README of each version opens its own guide: until the next one, /1.1/merge/ leads to /merge/.
(cd dist && find . -name index.html | cut -c2-) >"$work/pages"
while read -r page; do
    mkdir -p "dist/$NEWEST${page%/*}"
    to="/fluxio${page%index.html}"
    printf '<!doctype html><title>Fluxio</title><link rel="canonical" href="https://suixz.github.io%s"><meta http-equiv="refresh" content="0; url=%s"><a href="%s">Fluxio</a>\n' \
        "$to" "$to" "$to" >"dist/$NEWEST$page"
done <"$work/pages"
# A version that left the site leads to the newest one.
perl -pi -e 's{<head>}{<head><script>const [, , version, ...page] = location.pathname.split("/"); if (Number(version) > 0) location.replace("/fluxio/" + page.join("/"));</script>}' dist/404.html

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
