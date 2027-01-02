#!/usr/bin/env bash
# Takes the pictures of the guide again, on demo repositories: shots.sh [language] [everyday|further|pulling|exploring].
# On Linux, after `cargo build -p fluxio-app`. Needs xvfb, weston, xdotool, x11-utils, imagemagick and webp.
# The places to click are those of a window of 1400 × 848, in Lagon dark: look at the pictures afterwards.
set -euo pipefail
cd "$(dirname "$0")/../.."
root="$PWD"
work="$(mktemp -d)"
: >"$work/Fluxio.AppImage" # Fluxio offers the command and the menu entry to an AppImage only.
display=":${SHOTS_DISPLAY:-77}" # Another one lets two languages run at once.
running=()
stop() {
    for ((i = ${#running[@]} - 1; i >= 0; i--)); do kill "${running[i]}" 2>/dev/null || true; done
    running=()
    sleep 0.5
}
trap 'stop; rm -rf "$work"' EXIT

export HOME="$work/home" XDG_CONFIG_HOME="$work/home/.config" XDG_RUNTIME_DIR="$work/run" GIT_CONFIG_NOSYSTEM=1
mkdir -p "$XDG_CONFIG_HOME/fluxio" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
printf '[user]\n\tname = Alice Martin\n\temail = alice@example.test\n' >"$HOME/.gitconfig"
echo "PS1='\w \$ '" >"$HOME/.bashrc"
printf '[core]\nidle-time=0\n[shell]\npanel-position=top\nlocking=false\n' >"$work/weston.ini"

# The demo repository, with work in progress.
scripts/make-demo-repo.sh "$work/demos" >/dev/null 2>&1
demo="$work/demos/demo"
git -C "$demo" branch -q -u origin/main main
sed -i "s/^\$format = .*/\$format = 'j F Y';/; s,^// line 7,// dates are written in full," "$demo/src/app.php"
sed -i "s/return true;/return check(\$user, \$password);/" "$demo/src/login.php"
printf '<?php\nfunction check(string $user, string $password): bool\n{\n    return password_verify($password, hash_of($user));\n}\n' >"$demo/src/check.php"
printf '# Notes\n\n- dates in full\n- check the password\n' >>"$demo/NOTES.md"
git -C "$demo" add NOTES.md

settings="" # More of them, for the next start.

# start <language> <welcomed> [repository]
start() {
    stop
    printf '{"language": "%s", "welcomed": %s, "appearance": "dark", "theme": "lagon", "auto_fetch_told": true%s}' "$1" "$2" "$settings" \
        >"$XDG_CONFIG_HOME/fluxio/settings.json"
    Xvfb $display -screen 0 2800x1760x24 >/dev/null 2>&1 &
    running+=($!)
    for _ in {1..50}; do xdpyinfo -display $display >/dev/null 2>&1 && break; sleep 0.2; done
    DISPLAY=$display weston --backend=x11 --width=1400 --height=880 --scale=2 --config="$work/weston.ini" \
        --socket=fluxio >/dev/null 2>&1 &
    running+=($!)
    sleep 2
    env -u DISPLAY WAYLAND_DISPLAY=fluxio target/debug/fluxio --app-image "$work/Fluxio.AppImage" ${3:+"$3"} >/dev/null 2>&1 &
    running+=($!)
    sleep 4
    double 700 120 # Fills the screen.
    sleep 0.5
}
mouse() { DISPLAY=$display xdotool mousemove $(($1 * 2)) $(($2 * 2)) sleep 0.15 "${@:3}"; sleep 0.6; }
click() { mouse "$1" "$2" click 1; }
double() { mouse "$1" "$2" click --repeat 2 --delay 90 1; }
menu() { mouse "$1" "$2" click 3; }
key() { DISPLAY=$display xdotool key "$1"; sleep 0.6; }
write() { DISPLAY=$display xdotool type --delay 40 "$1"; sleep 0.8; }

# shot <name> [x y width height]: the window without the bar of the system, or a part of it.
shot() {
    mouse 1398 878
    sleep 0.6
    local x="${2:-0}" y="${3:-32}" w="${4:-1400}" h="${5:-848}"
    DISPLAY=$display import -window root -crop $((w * 2))x$((h * 2))+$((x * 2))+$((y * 2)) +repage "$work/shot.png"
    cwebp -quiet -q 86 "$work/shot.png" -o "$folder/$1.webp"
    echo "$folder/$1.webp"
}

# action <words>: runs an action of the palette.
action() { key ctrl+p; write "$1"; key Return; sleep 1; }

# fresh: another demo repository, clean, in the home folder.
fresh() {
    stop
    rm -rf "$HOME/Projects"
    scripts/make-demo-repo.sh "$HOME/Projects" >/dev/null 2>&1
    demo="$HOME/Projects/demo"
    git -C "$demo" branch -q -u origin/main main
}

# write_files <title> <total> <due> <time zone> <description> <message>: a commit that another one will be in conflict with.
write_files() {
    printf '%s\n' '<?php' '' 'function title(int $n): string' '{' "    return $1;" '}' '' 'function total(array $lines): float' '{' \
        "    $2" '}' '' 'function due(DateTime $day): string' '{' "    return $3;" '}' >"$demo/src/invoice.php"
    printf 'name: demo\ntimezone: %s\n' "$4" >"$demo/config/settings.yaml"
    printf '# Demo\n\n%s\n' "$5" >"$demo/README.md"
    git -C "$demo" add -A
    git -C "$demo" commit -qm "$6"
}

# archive: a repository with a very long history.
archive() {
    local repo="$HOME/Projects/archive"
    git init -q -b main "$repo"
    awk 'BEGIN {
        split("Alice Martin,Bob Durand,Chloe Petit", who, ",")
        split("Fix the login,Add the report,Sort the invoices,Write the tests,Update the page", what, ",")
        for (i = 0; i < 120000; i++) {
            text = what[i * 7 % 5 + 1]
            printf "commit refs/heads/main\ncommitter %s <team@example.test> %d +0000\n", who[i % 3 + 1], 1500000000 + i * 1800
            printf "data %d\n%s\n", length(text), text
        }
    }' | git -C "$repo" fast-import --quiet
}

everyday() {
    start "$language" false
    click 1328 846
    shot first-launch
    click 1328 846
    click 1328 846
    shot setup-computer

    start "$language" true "$demo"
    shot push 0 80 1400 250
    double 318 387
    shot branch-twin 330 270 760 440
    key Escape
    click 660 356
    shot graph
    click 660 201
    shot stash
    click 660 170
    click 1190 678
    if [ "$language" = fr ]; then write "Corrige la connexion"; else write "Check the password"; fi
    shot commit
    click 1100 248
    click 841 155
    shot diff
    click 485 155
    shot editor
    key Escape
    key Escape
    menu 660 387
    click 750 473
    shot reset 380 160 640 640
    key Escape
    double 660 541
    shot checkout-commit 380 300 660 360
    key Escape
    key ctrl+shift+o
    shot clone 400 130 600 650
    key Escape
    key ctrl+f
    write report
    shot search
}

further() {
    local tag="tag on head" folders="folders" job="Work" journal="git journal" other
    if [ "$language" = fr ]; then tag="tag sur head" folders="dossiers" job="Travail" journal="journal git"; fi

    # A merge in conflict.
    fresh
    write_files "'Invoice ' . \$n" 'return sum($lines);' '$day' UTC "A demo." "Add invoices"
    git -C "$demo" checkout -q -b feature/shipping
    write_files "'Invoice no. ' . \$n" $'$sum = sum($lines) + SHIPPING;\n    log_total($sum);\n    return $sum;' '$day->modify("+30 days")' Europe/Paris "A demo with invoices." "Add the shipping"
    git -C "$demo" checkout -q main
    write_files "'Invoice ' . \$n . ' (copy)'" $'check($lines);\n    $sum = sum($lines);\n    return round($sum, 2);' '$day->format("j F Y")' Europe/London "A small demo." "Round the total"
    git -C "$demo" merge -q feature/shipping >/dev/null 2>&1 || true
    start "$language" true "$demo"
    click 1170 151
    shot conflicts 0 80 1400 400
    click 985 415
    sleep 1
    shot conflict 0 80 1400 680

    # A push refused, because the remote branch went further, and what git answered.
    fresh
    git -C "$demo" remote set-url origin ../origin.git
    other="$(git -C "$demo" commit-tree -p origin/main -m "Fix the export" 'origin/main^{tree}')"
    git -C "$demo" push -q origin "$other:refs/heads/main"
    git -C "$demo" update-ref refs/remotes/origin/main "$other~1"
    start "$language" true "$demo"
    double 318 391
    sleep 1.5
    double 318 236
    sleep 1.5
    click 985 107
    sleep 1.5
    key Escape
    action "$journal"
    click 400 655
    sleep 6 # The notice of the checkout goes away.
    shot journal

    # A branch without any merge, to rebase.
    fresh
    git -C "$demo" checkout -q feature/report
    start "$language" true "$demo"
    menu 660 685
    click 830 535
    click 600 291
    key f
    click 600 255
    key r
    sleep 1 # The plan is tried out again.
    shot rebase 0 80 1400 400
    key Escape
    key Escape
    menu 660 685
    click 830 535
    click 600 255
    key alt+Down
    sleep 1
    shot rebase-stop 275 122 1125 300
    key Escape
    key Escape
    key ctrl+y
    shot reflog
    key Escape
    action "$tag"
    shot tag 460 300 480 360
    key Escape
    action "$folders"
    shot folders 460 330 480 300

    # A history long enough for a commit-graph.
    archive
    start "$language" true "$HOME/Projects/archive"
    shot commit-graph 276 580 730 298

    # GitFlow, a hook, a worktree and a submodule.
    fresh
    git -C "$demo" checkout -q -b develop
    git -C "$demo" checkout -q -b feature/export-pdf
    printf '<?php\n// pdf\n' >"$demo/src/pdf.php"
    git -C "$demo" add src/pdf.php
    git -C "$demo" commit -qm "Export to PDF"
    for pair in branch.master=main branch.develop=develop prefix.feature=feature/ prefix.release=release/ \
        prefix.hotfix=hotfix/ prefix.versiontag=v; do
        git -C "$demo" config "gitflow.${pair%%=*}" "${pair#*=}"
    done
    git -C "$demo" worktree add -q "$HOME/Projects/demo-login" feature/login
    git -C "$demo" -c protocol.file.allow=always submodule add -q "$HOME/Projects/origin.git" libs/dates 2>/dev/null
    git -C "$demo" commit -qm "Add the dates library"
    printf '#!/bin/sh\n# Refuses the commit when this command fails.\nphp -l src/app.php\n' >"$demo/.git/hooks/pre-commit"
    chmod +x "$demo/.git/hooks/pre-commit"
    start "$language" true "$demo"
    click 231 267
    sleep 1
    shot gitflow 400 290 600 380
    key Escape
    action "git hooks"
    shot hooks 195 150 1010 660
    key Escape
    action worktree
    write "feature/csv"
    shot worktree 440 270 530 420
    key Escape
    key ctrl+grave
    sleep 1
    write "git status"
    key Return
    shot terminal

    # The settings are a window of their own.
    settings=', "profiles": [{"id": 1, "label": "'$job'", "name": "Alice Martin", "email": "alice@company.test", "folders": ["'$HOME'/Projects"]}]'
    start "$language" true "$demo"
    settings=""
    key ctrl+comma
    click 381 276
    shot settings 318 168 836 520
    click 381 352
    shot profiles 318 168 836 520
}

# elsewhere <file>: a commit that someone else has pushed on main.
elsewhere() {
    rm -rf "$work/other"
    git clone -q "$(dirname "$demo")/origin.git" "$work/other"
    printf '# %s\n' "$1" >"$work/other/$1"
    git -C "$work/other" add "$1"
    git -C "$work/other" commit -qm "Add $1"
    git -C "$work/other" push -q origin HEAD:main
}

# A local merge, and a pull by rebase.
pulling() {
    fresh
    git -C "$demo" stash clear
    git -C "$demo" checkout -q -b feature/invoices main~1
    for file in export format; do
        printf '<?php\n// %s\n' "$file" >"$demo/src/$file.php"
        git -C "$demo" add "src/$file.php"
        git -C "$demo" commit -qm "Add $file.php"
    done
    git -C "$demo" checkout -q main
    git -C "$demo" merge -q --no-ff --no-edit feature/invoices
    elsewhere CHANGES.md
    start "$language" true "$demo"
    action "pull (rebase)"
    sleep 2
    shot pull-merges 400 240 600 470
}

# adds <file> <line> <message>: a commit that adds a line to a file.
adds() {
    mkdir -p "$(dirname "$demo/$1")"
    printf '%s\n' "$2" >>"$demo/$1"
    git -C "$demo" add -A
    git -C "$demo" commit -qm "$3"
}

# both <y> <y>: selects the commits of two rows.
both() {
    click 660 "$1"
    DISPLAY=$display xdotool keydown ctrl
    click 660 "$2"
    DISPLAY=$display xdotool keyup ctrl
    sleep 2
}

# Several commits of a branch, apart, then the graph reduced to it.
exploring() {
    fresh
    git -C "$demo" stash clear
    git -C "$demo" checkout -q -b feature/invoices
    adds src/invoice.php '<?php' "Add the invoices"
    adds src/export.php '<?php' "Add the export"
    adds CHANGES.md '- Invoices' "Write the changes"
    adds src/invoice.php '// The total, taxes included.' "Count the taxes"
    adds docs/invoices.md '# Invoices' "Explain the invoices"
    start "$language" true "$demo"
    both 170 263
    shot together
    both 201 325
    shot together-missing 1050 138 334 490
    click 660 170
    if [ "$language" = fr ]; then action "a ma branche"; else action "to my branch"; fi
    shot focus
    click 502 153
    shot focus-base 240 130 620 330
    key Escape
}

for language in ${1:-en fr}; do
    folder="$root/site/src/assets/shots/$language"
    mkdir -p "$folder"
    for part in ${2:-everyday further pulling exploring}; do $part; done
done
