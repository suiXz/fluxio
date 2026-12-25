#!/usr/bin/env bash
# Makes the installer of Fluxio (Windows only, in the shell of git): make-setup.sh <build> <folder> <licenses>.
# The build is the folder where cargo put the programs. Prints the path of the installer.
set -euo pipefail
cd "$(dirname "$0")/.."
build="$1"
folder="$2"
licenses="$3"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/fluxio-app/Cargo.toml)"
name="Fluxio-$version-x64-setup.exe"

# The shell of git takes what starts with a slash for a path: here, it is an option.
export MSYS2_ARG_CONV_EXCL='*'
absolute() { cygpath --windows --absolute "$1"; }

# Inno Setup, which makes the installer: kept with the build, like the licenses.
inno=target/inno-setup-7.1.1
# Not $inno.exe: the shell of git would take one for the other.
if [ ! -f "$inno/ISCC.exe" ]; then
    curl -fsSLo "$inno-installer.exe" https://github.com/jrsoftware/issrc/releases/download/is-7_1_1/innosetup-7.1.1-x64.exe
    echo "8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0  $inno-installer.exe" | sha256sum --check --quiet
    chmod +x "$inno-installer.exe"
    # It says nothing by itself when it fails.
    if ! "$inno-installer.exe" /VERYSILENT /SUPPRESSMSGBOXES /CURRENTUSER /PORTABLE=1 \
        "/DIR=$(absolute "$inno")" "/LOG=$(absolute "$inno.log")"; then
        cat "$inno.log" >&2
        exit 1
    fi
fi

mkdir -p "$folder"
"$inno/ISCC.exe" --quiet "-DVersion=$version" "-DBuild=$(absolute "$build")" "-DLicenses=$(absolute "$licenses")" \
    "-O$(absolute "$folder")" "$(absolute packaging/windows/fluxio.iss)" >&2
(cd "$folder" && sha256sum "$name" >"$name.sha256")
echo "$folder/$name"
