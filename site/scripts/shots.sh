#!/usr/bin/env bash
# Takes every picture of the guide again, in each language, on the demo repository: shots.sh [language].
# On Linux, after `cargo build -p fluxio-app`. Needs xvfb, weston, xdotool, x11-utils, imagemagick and webp.
# The places to click are those of a window of 1400 × 848, in Lagon dark: look at the pictures afterwards.
set -euo pipefail
cd "$(dirname "$0")/../.."
root="$PWD"
work="$(mktemp -d)"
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

# start <language> <welcomed> [repository]
start() {
    stop
    printf '{"language": "%s", "welcomed": %s, "appearance": "dark", "theme": "lagon"}' "$1" "$2" \
        >"$XDG_CONFIG_HOME/fluxio/settings.json"
    Xvfb $display -screen 0 2800x1760x24 >/dev/null 2>&1 &
    running+=($!)
    for _ in {1..50}; do xdpyinfo -display $display >/dev/null 2>&1 && break; sleep 0.2; done
    DISPLAY=$display weston --backend=x11 --width=1400 --height=880 --scale=2 --config="$work/weston.ini" \
        --socket=fluxio >/dev/null 2>&1 &
    running+=($!)
    sleep 2
    env -u DISPLAY WAYLAND_DISPLAY=fluxio target/debug/fluxio ${3:+"$3"} >/dev/null 2>&1 &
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

for language in ${1:-en fr}; do
    folder="$root/site/src/assets/shots/$language"
    mkdir -p "$folder"
    start "$language" false
    click 1328 846
    shot first-launch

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
    key Escape
    key Escape
    menu 660 387
    click 750 473
    shot reset 380 160 640 640
    key Escape
    key ctrl+shift+o
    shot clone 400 130 600 650
    key Escape
    key ctrl+f
    write report
    shot search
done
