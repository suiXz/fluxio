#!/usr/bin/env bash
# Builds a deterministic demo repository: <dir>/demo and its remote <dir>/origin.git.
set -euo pipefail

target="${1:?usage: make-demo-repo.sh <empty-or-missing-dir>}"
if [ -e "$target" ] && [ -n "$(ls -A "$target")" ]; then
  echo "error: $target exists and is not empty" >&2
  exit 1
fi
mkdir -p "$target"
target="$(cd "$target" && pwd)"

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
T=1767600000 # 2026-01-05 09:00 +0100

as_user() { export GIT_AUTHOR_NAME="$1" GIT_AUTHOR_EMAIL="$2" GIT_COMMITTER_NAME="$1" GIT_COMMITTER_EMAIL="$2"; }
alice() { as_user "Alice Martin" "alice@example.test"; }
bruno() { as_user "Bruno Petit" "bruno@example.test"; }
chloe() { as_user "Chloé Durand" "chloe@example.test"; }
tick() { T=$((T + 3600)); export GIT_AUTHOR_DATE="@$T +0100" GIT_COMMITTER_DATE="@$T +0100"; }
commit() { tick; git add -A; git commit -q -m "$1"; }
merge() { tick; git merge -q --no-ff -m "$1" "${@:2}"; }
app_php() {
  printf '%s\n' '<?php' '// line 2' '// line 3' '// line 4' "\$format = '$1';" \
    '// line 6' '// line 7' '// line 8' '// line 9' 'echo date($format);' > src/app.php
}

git init -q -b main "$target/demo"
cd "$target/demo"

alice
printf '# Demo\n' > README.md
mkdir -p src && app_php 'd/m/Y'
commit "Initial commit"
mkdir -p config && printf 'name: demo\n' > config/app.yaml
commit "Add config"
git tag v0.1

bruno
git checkout -q -b feature/login
printf '%s\n' '<?php' 'function login($user, $password) {' '    return true;' '}' > src/login.php
commit "Add login form"

chloe
git checkout -q -b feature/report main
printf '%s\n' '<?php' '// report' > src/report.php
commit "Report skeleton"

bruno
git checkout -q feature/login
printf '%s\n' '<?php' 'function login($user, $password) {' "    if (\$user === '' || \$password === '') {" \
  '        return false;' '    }' '    return true;' '}' > src/login.php
commit "Validate login input"

alice
git checkout -q main
printf '# Demo\n\nA demo repository.\n' > README.md
commit "Fix typo in README"

chloe
git checkout -q feature/report
printf '// totals\n' >> src/report.php
commit "Report totals"

alice
git checkout -q main
merge "Merge branch 'feature/login'" feature/login

bruno
git checkout -q -b feature/export
printf '%s\n' '<?php' '// export' > src/export.php
commit "Add CSV export"
mkdir -p assets && printf '\211PNG\r\n\032\n\000\000\000\rIHDR' > assets/logo.png
tick; export GIT_AUTHOR_DATE="@1735689600 +0100" # backdated author date
git add -A; git commit -q -m "Add logo"

chloe
git checkout -q feature/report
printf '// filters\n' >> src/report.php
commit "Report filters"

alice
git checkout -q -b bugfix/date main
app_php 'Y-m-d'
commit "Fix date format"
git checkout -q main
git merge -q --ff-only bugfix/date
git branch -q -D bugfix/date

chloe
git checkout -q feature/report
printf '// export button\n' >> src/report.php
commit "Report export button"

alice
git checkout -q main
git mv config/app.yaml config/settings.yaml
commit "Rename config"
tick; git tag -a v1.0 -m "Release 1.0"

bruno
for topic in a b c; do
  git checkout -q -b "topic/$topic" main
  printf '<?php // topic %s\n' "$topic" > "src/topic_$topic.php"
  commit "Topic $topic"
done
alice
git checkout -q main
merge "Merge topics a, b and c" topic/a topic/b topic/c

chloe
git checkout -q feature/report
printf '// polish\n' >> src/report.php
commit "Report polish"

alice
git checkout -q --orphan gh-pages
git rm -rqf .
mkdir -p docs && printf '<h1>Docs</h1>\n' > docs/index.html
commit "Publish docs"
git checkout -q main

git init -q --bare -b main "$target/origin.git"
git remote add origin "$target/origin.git"
git push -q origin main feature/export
git remote set-head origin main

bruno
git clone -q -b feature/export "$target/origin.git" "$target/tmp-clone"
printf '// remote tweak\n' >> "$target/tmp-clone/src/export.php"
tick; git -C "$target/tmp-clone" commit -qam "Tweak export on remote"
git -C "$target/tmp-clone" push -q origin feature/export
rm -rf "$target/tmp-clone"
git fetch -q origin

alice
printf 'local\n' > NOTES.md
commit "Local work not pushed"
printf 'draft\n' >> NOTES.md
tick; git stash push -q -m "WIP notes"
printf '# Demo\n\nA demo repository, WIP.\n' > README.md
tick; git stash push -q -m "WIP readme tweak"

echo "$target/demo"
