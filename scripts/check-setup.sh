#!/usr/bin/env bash
# Checks an installer as its user gets it (Windows only, in the shell of git): check-setup.sh <file>.
# It takes the place of the Fluxio of this account, then removes it.
set -euo pipefail
setup="$(readlink -f "$1")"
(cd "$(dirname "$setup")" && sha256sum --check --quiet "$(basename "$setup").sha256")
place="$(cygpath --unix "$LOCALAPPDATA")/Programs/Fluxio"
shortcut="$(cygpath --unix "$APPDATA")/Microsoft/Windows/Start Menu/Programs/Fluxio.lnk"

# The shell of git takes what starts with a slash for a path: here, it is an option.
export MSYS2_ARG_CONV_EXCL='*'
silently() { "$@" /VERYSILENT /SUPPRESSMSGBOXES; }
is_open() { tasklist /v /fo csv /nh /fi "IMAGENAME eq fluxio.exe" | grep '"Fluxio[^"]*"' >/dev/null; }
is_closed() { ! tasklist /fo csv /nh | grep '"fluxio.exe"' >/dev/null; }
is_gone() { [ ! -e "$place" ]; }
is_in_path() { reg query 'HKCU\Environment' /v Path | grep --fixed-strings 'Programs\Fluxio\bin' >/dev/null; }

step() { echo "- $1"; }
fail() {
    echo "$1" >&2
    exit 1
}
wait_until() {
    local end=$((SECONDS + 60))
    until "$1"; do
        [ "$SECONDS" -lt "$end" ] || fail "$2"
        sleep 0.5
    done
}
close() {
    taskkill /im fluxio.exe
    wait_until is_closed "the app did not close"
}

step "install"
silently "$setup"
test -s "$place/licenses.txt"
is_in_path || fail "the terminals do not know the command"
# Every Windows has its own libraries, but not those of Visual Studio.
if grep --text --ignore-case --only-matching 'vcruntime[0-9_]*\.dll\|msvcp[0-9_]*\.dll' "$place"/{,bin/}fluxio.exe; then
    fail "a new Windows does not have the libraries above"
fi

step "open from the Start menu"
cmd /c start "" "$(cygpath --windows "$shortcut")"
wait_until is_open "the Start menu opened no window"
step "refuse to remove it while it is open"
if silently "$place/unins000.exe"; then
    fail "the app was removed while it was open"
fi
step "update, which closes the old one"
silently "$setup"
wait_until is_closed "the app is still the old one"

step "update by itself: wait for the old one, then open the new one"
"$place/fluxio.exe" &
wait_until is_open "the app opened no window"
silently "$setup" /UPDATE /REOPEN &
update=$!
sleep 3
is_open || fail "the installer did not wait for the app to quit"
close
wait "$update"
wait_until is_open "the new app did not open"
close

step "open from the command"
"$place/bin/fluxio.exe"
wait_until is_open "the command opened no window"
close
step "remove"
silently "$place/unins000.exe"
wait_until is_gone "files are left in $place"
[ ! -e "$shortcut" ] || fail "the Start menu still has the app"
if is_in_path; then
    fail "the terminals still know the command"
fi
