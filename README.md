<p align="center"><img src="packaging/icon.png" width="128" alt=""></p>

<h1 align="center">Fluxio</h1>

<p align="center">
  <strong>A fast, visual Git GUI. Free, native on macOS, Linux and Windows, written in Rust.</strong>
</p>

<p align="center">
  <strong><a href="https://suixz.github.io/fluxio/1.5/">Read the documentation</a></strong><br>
  A guide with pictures, in English and <a href="https://suixz.github.io/fluxio/1.5/fr/">in French</a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="docs/features.md">All the features</a> ·
  <a href="docs/shortcuts.md">Shortcuts</a> ·
  <a href="#build-and-change-fluxio">Build and change it</a>
</p>

<p align="center">
  <img src="docs/images/lagon-dark.webp" width="100%" alt="Fluxio in Lagon, its first theme, in dark: a see-through frame around the commit graph, with the branches on the left, the labels and colored lanes in the middle, and the selected commit with its files on the right">
</p>

## Why Fluxio

- **Fast.** About 0.4 s from launch to the first frame, and under 100 MB of memory on day-to-day
  repositories (measured on a Mac).
- **Safe.** It asks before anything is lost for good, and *Undo* takes back most actions.
- **Live.** Save a file or commit from your terminal: the graph follows by itself.
- **Private.** No account and no telemetry. The daily look for a new version sends nothing about you, and can
  be turned off.
- **Just Git.** No issue tracker, no hosting service, no AI features.

## Install

| System | You need | Download from the [latest release](https://github.com/suiXz/fluxio/releases/latest) |
|---|---|---|
| [**macOS**](#macos) | macOS 15 or later, Apple chip | `Fluxio-x.y.z-arm64.dmg` |
| [**Linux**](#linux) | A system from 2022 or later, Intel or AMD | `Fluxio-x.y.z-x86_64.AppImage` |
| [**Windows**](#windows) | Windows 10 or 11, Intel or AMD | `Fluxio-x.y.z-x64-setup.exe` |

> [!NOTE]
> **Your system may warn you the first time.** Fluxio is free and has no paid developer certificate, so
> macOS and Windows do not know who made it. The warning does not mean that something bad was found. The
> steps below say how to go past it, and you can [check your download](docs/install.md#check-your-download)
> first.

### macOS

1. Open the `.dmg` and drag Fluxio into *Applications*.
2. Open Fluxio. macOS blocks it and offers to move it to the Trash: choose **Done**.
3. Go to *System Settings › Privacy & Security*, scroll down and choose **Open Anyway**, then confirm.

You do this when you install Fluxio by hand, not at each start. Git comes with the app: nothing else to install.

### Linux

1. Make the file executable: `chmod +x Fluxio-*.AppImage`
2. Open it.

Linux shows no signature warning. Fluxio uses the `git` of your system. If a message says that FUSE is
missing, install the `fuse3` package.

### Windows

1. Install [Git for Windows](https://git-scm.com/downloads/win) if you do not have it.
2. Open the `.exe`. When Windows says that it protected your PC, choose **More info**, then **Run anyway**.
3. Choose **Install**. No administrator password is needed.

If there is no *Run anyway* and Windows speaks of *Smart App Control*, see
[what you can do](docs/install.md#smart-app-control).

Fluxio then updates itself: it downloads each new version, and asks before it restarts. You can turn that off.

**More in the [installation guide](docs/install.md):** update, uninstall, the `fluxio` command, building
from source, and what to do when something goes wrong.

## What it does

- **See your history**: a graph with colored lanes, search by message, content or file, blame, file history,
  and the checkout of any commit.
- **Commit with care**: stage files, hunks or single lines, sign, amend, commit and push in one go.
- **Move branches around**: drag one onto another to merge or rebase, cherry-pick, revert, worktrees, Git flow.
- **Rewrite with confidence**: an interactive rebase you order by dragging, which says beforehand where it
  would stop on a conflict, with *Undo*.
- **Solve conflicts**: your work, the result and what comes in, side by side, line by line if you
  want, and a wand for the simple ones.
- **Stay in one window**: tabs, a terminal, a file editor, a journal of the git commands, and a command palette
  (⌘P or Ctrl+P).

<p align="center">
  <img src="docs/images/rebase.webp" width="100%" alt="The plan of an interactive rebase, in Lagon: five commits to reorder by dragging, one of them set to fixup">
  <br><em>An interactive rebase: drag the commits, and choose what to do with each one.</em>
</p>

<p align="center">
  <img src="docs/images/conflicts.webp" width="100%" alt="The conflict editor, in Galet: the current branch on the left, the result in the middle, the other branch on the right, with an arrow to take each side and a wand for the simple conflict">
  <br><em>A conflict being solved: your work, the result, and what comes in.</em>
</p>

The [complete list](docs/features.md) has the rest: stashes, tags, submodules, Git LFS, git hooks,
patches, profiles and more.

## Three themes, in light and dark

<p align="center">
  <img src="docs/images/galet-light.webp" width="49%" alt="The same repository in Galet, in light: calm warm grays, outlined labels, and colors only in the graph">
  <img src="docs/images/recif-dark.webp" width="49%" alt="The same repository in Récif, in dark: a coral band at the top, filled labels and a colored band on each commit">
  <br><em>Galet, quiet and outlined, and Récif, with bold blocks of color. Lagon, see-through, is at the top of the page.</em>
</p>

The interface is in English and in French.

## Build and change Fluxio

You need `git` and [Rust through rustup](https://rustup.rs), which installs the right version by itself.

```bash
git clone https://github.com/suiXz/fluxio.git
cd fluxio
cargo run -p fluxio-app     # Runs the app in development mode
make install                # On a Mac: builds the app and installs it
```

- **[Build from source](docs/install.md#build-from-source)**: what each system needs, step by step.
- **[Contributing](CONTRIBUTING.md)**: the commands, the tests, the architecture and the translations.
- **[How the graph works](docs/architecture/graph.md)**: how the lanes are laid out and drawn.

## How it is made

**Openly vibe-coded.** Fluxio is built by a web developer working hand in hand with an AI coding
assistant: I decide what it should do, review every change and test it daily; the AI writes most of the
Rust. The same automated tests run on macOS, Linux and Windows. I use Fluxio every day on a Mac; on Linux
and Windows it is newer and has been used less.

What changed in each version is in the [changelog](CHANGELOG.md).

## License

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or the
[MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
