# Installing Fluxio

The [README](../README.md#install) has the short version. Here is the rest.

- [Why your system warns you](#why-your-system-warns-you)
- [Check your download](#check-your-download)
- [macOS](#macos) · [Linux](#linux) · [Windows](#windows)
- [The `fluxio` command](#the-fluxio-command)
- [Build from source](#build-from-source)

## Why your system warns you

macOS and Windows trust an app when its maker is registered with Apple, or has a certificate that Windows
knows. Fluxio has neither. The warning says that the maker is unknown, not that something bad was found.

| System | What you see | What to do |
|---|---|---|
| macOS | The app is blocked, with an offer to move it to the Trash | *Done*, then *System Settings › Privacy & Security › Open Anyway* |
| Linux | Nothing | Make the file executable |
| Windows | "Windows protected your PC" | *More info*, then *Run anyway* |
| Windows 11 with Smart App Control | The app is blocked, without a choice | See [Smart App Control](#smart-app-control) |

Only download Fluxio from its [releases page](https://github.com/suiXz/fluxio/releases).

## Check your download

Each file of a release has a `.sha256` file next to it. Download both in the same folder, then:

| System | Command | What to look for |
|---|---|---|
| macOS | `shasum -a 256 Fluxio-*.dmg` | The same code as in the `.sha256` file |
| Linux | `sha256sum --check Fluxio-*.sha256` | `OK` |
| Windows | `certutil -hashfile Fluxio-x.y.z-x64-setup.exe SHA256` | The same code as in the `.sha256` file |

## macOS

For Macs with an Apple chip, macOS 15 or later. With an Intel chip,
[build Fluxio from source](#build-from-source).

**There is no *Open Anyway* button.** It only shows after macOS has blocked the app: open Fluxio once more,
choose *Done*, then go back to *Privacy & Security* and scroll down.
[Apple explains it too](https://support.apple.com/en-us/102445).

**Git.** Fluxio uses your own `git` or, when there is none, the one it comes with, Git LFS included. You can
choose in *Settings › Git*.

**Update by hand.** Replace the app in *Applications* with the new one, then allow it again. Your settings stay.

**Uninstall.** Move Fluxio from *Applications* to the Trash.

**Used `make install` before?** That app is in `~/Applications`: delete it, then install the command
again from the menu, or you will have two copies of Fluxio that share their settings.

## Linux

For a PC with an Intel or AMD processor, a system from 2022 or later (Ubuntu 22.04, Debian 12, Fedora…)
and a Vulkan driver, which desktops usually have.

The AppImage is the whole app in one file: keep it where you want. *Settings › General* adds Fluxio to the
menu of your applications.

**FUSE is missing.** Install the `fuse3` package, for example `sudo apt install fuse3` on Ubuntu and Debian.

**Update by hand.** Download the new file, make it executable and open it: the menu and the command follow. Your
settings stay.

**Uninstall.** Remove Fluxio from the menu and the command in *Settings › General*, then delete the file.

## Windows

For Windows 10 or 11 with an Intel or AMD processor, and
[Git for Windows](https://git-scm.com/downloads/win).

**Update by hand.** Open the new installer. Windows may warn again.

**Uninstall.** Use *Settings › Apps* in Windows. Your Fluxio settings stay.

### Smart App Control

Some Windows 11 computers have *Smart App Control* turned on. It blocks the apps it does not know, and
[Microsoft gives no way to allow a single one](https://support.microsoft.com/en-us/topic/what-is-smart-app-control-285ea03d-fa88-4d56-882e-6698afdb7003).

The only way to run Fluxio there is to turn it off for the whole computer, in *Windows Security › App &
browser control*. It protects you from other apps too, and turning it on again can take a recent Windows
update, or a reset of the PC. **We do not advise doing that only for Fluxio.**

## The `fluxio` command

| System | How to get it |
|---|---|
| macOS | *Fluxio › Install the fluxio Command…* |
| Linux | *Settings › General* |
| Windows | The installer adds it to the terminals you open next |

| Launch | Opens |
|---|---|
| `fluxio` | The repository of the current folder, in a new window |
| `fluxio <path>` | That repository |
| Fluxio from its icon | The tabs of the last session, or a welcome screen with recent repositories |

## New versions

Fluxio looks for a new version on GitHub once a day, without sending anything about you. It downloads it in the
background, then asks whether to restart. If you choose *Later*, the new version takes the place of the old one
when you quit. Your tabs and settings stay.

*Settings › General* gives the choice:

| Choice | What Fluxio does |
|---|---|
| *Automatic* (at first) | Downloads the new version in the background, then asks to restart |
| *Notify Me* | Tells you, and downloads nothing before your click |
| *On Demand* | Never connects by itself |

*Check for Updates…* in the menu looks at once.

**From 0.27 or before.** Those versions cannot update themselves: download the new one and install it by hand,
once.

## Build from source

For a Mac with an Intel chip, or to change Fluxio. You need `git` and [Rust through rustup](https://rustup.rs):
the exact version is pinned in `rust-toolchain.toml` and installed automatically.

| System | What else you need |
|---|---|
| macOS | Apple's command line tools: `xcode-select --install` |
| Linux | The packages below |
| Windows | The C++ build tools of Visual Studio, which rustup offers to install |

On Ubuntu and Debian:

```bash
sudo apt install gcc g++ clang libfontconfig-dev libwayland-dev libwebkit2gtk-4.1-dev \
  libxkbcommon-x11-dev libx11-xcb-dev libssl-dev libzstd-dev libvulkan1
```

Then, on the three systems:

```bash
git clone https://github.com/suiXz/fluxio.git
cd fluxio
cargo run --release -p fluxio-app
```

This builds Fluxio and opens it. The first build takes a while. To work on the code, leave out `--release`: it
builds faster, and the app runs slower.

**Install it on a Mac.** `make install` builds Fluxio and installs `~/Applications/Fluxio.app`, and a `fluxio`
command in `~/.local/bin`. Run it again after pulling new changes.

**Make a file to share.** `make dmg`, `make appimage` and `make setup` build the files of a release. What they
need, the tests and the architecture are in [CONTRIBUTING.md](../CONTRIBUTING.md).
