<p align="center"><img src="packaging/icon.png" width="128" alt=""></p>

# Fluxio

**A fast, visual Git GUI — free, native on macOS, Linux and Windows, written in Rust.**

Today Fluxio shows a repository (graph, uncommitted changes, diffs, file history, blame), commits,
stashes, acts on branches, pulls, pushes, cherry-picks, reverts, merges, rebases interactively and
resolves conflicts. The rest comes next, step by step; see the [roadmap](#roadmap).

<p align="center">
  <img src="docs/images/lagon-dark.webp" width="100%" alt="Fluxio in Lagon, its first theme, in dark: a see-through frame around the commit graph, with the branches on the left, the labels and colored lanes in the middle, and the selected commit with its files on the right">
  <img src="docs/images/galet-light.webp" width="49%" alt="The same repository in Galet, in light: calm warm grays, outlined labels, and colors only in the graph">
  <img src="docs/images/recif-dark.webp" width="49%" alt="The same repository in Récif, in dark: a coral band at the top, filled labels and a colored band on each commit">
  <br><em>Three themes, each in light and dark: Lagon (above), Galet and Récif.</em>
</p>

> **Openly vibe-coded.** Fluxio is built by a web developer working hand in hand with an AI
> coding assistant: I decide what it should do, review every change and test it daily; the AI
> writes most of the Rust. The aim is simple — a Git GUI that is quick, pleasant to read and
> **open to everyone**. Automated tests, strict linting and a small, layered architecture keep
> the code honest.

## Why Fluxio

- **Fast and light.** A native, GPU-rendered interface: about 0.4 s from launch to the first
  frame and under 100 MB of memory on the author's day-to-day repositories (measured on a Mac).
  Only the visible rows are drawn, so long histories stay smooth.
- **Safe.** Fluxio acts only when you ask: when git refuses, you see why. What would be lost for
  good, such as a discard, asks first; a force push lists the commits the server would lose, and
  sends nothing if the server has moved since. Opening a repository writes nothing to
  it and runs none of its programs.
- **Live.** The graph and the uncommitted files refresh by themselves (a file saved or a commit
  made in your editor, a fetch or a checkout in your terminal).
- **Private.** No account and no telemetry. Only the clone, fetch, pull or push you ask for uses the
  network, and one look a day on GitHub for a new version, which sends nothing about you and can be
  turned off in *Settings › General*.
- **Just Git.** No issue tracker, no hosting service, no AI features: a tool for Git itself.

## Features

The shortcuts are those of a Mac: on Linux and Windows, ⌘ is Ctrl and ⌥ is Alt.

- Command palette (⌘P): one field for every action, the branches and tags, and the files. Enter shows
  a branch or the history of a file, ⌘Enter checks it out or opens it in your editor, Tab lists what
  else can be done with it.
- Clone a repository in its own tab, with its progress and a clean stop; start an empty one, or make
  one of a plain folder.
- Sign in when a server asks: a card takes the user name and the token, the passphrase of an SSH key, or
  shows the fingerprint of a new server. The keychain of the system can keep them, and Settings forgets them.
- Commit graph with colored lanes, merges, octopus merges and orphan branches.
- Branch and tag column, each label linked to its commit; the current branch stands out, and icons tell
  the branches on this computer from those on a remote.
- Stashes drawn as dashed boxes, linked to the commit they were made on.
- Uncommitted changes in a row above the commits: unstaged and staged files, with their diffs,
  updated as you save.
- Select text with the mouse in a diff or a blame and copy it (⌘C, ⌘A or right click), without the line
  numbers and the + and − signs; side by side, only the side you started on is taken.
- Stage, unstage or discard files; stage hunks or single lines from the diff; commit and amend.
- Choose several files with ⌘ click or ⇧ click, then stash, stage or discard them alone.
- Take a file as it was in a commit, or just before it (right click); changes never committed can go to
  a stash first.
- Ignore a new file, the files of its kind or its folder (right click), with *Undo*.
- Stash, pop, apply and drop.
- Side panel with local branches grouped in folders, remotes, stashes and tags, plus a filter.
- Check out a branch with a double click on it in the side panel or on its label in the graph;
  create, rename or delete one (right click).
- A toolbar with *Pull*, *Push*, *Branch*, *Stash* and *Pop*; commits to pull and to push show as
  ↓ and ↑, there and next to each local branch.
- Remotes: see each one with its address, add, rename, change or remove one. Passwords written in an
  address stay hidden.
- Fetch from one remote or from them all; pull by merge, fast-forward only or rebase, chosen for
  each repository; push, or force push with a lease after seeing which commits the server would
  lose.
- Cherry-pick a commit onto the current branch, revert one of its commits, or merge a branch or a
  commit into it (right click). A merge window shows how many commits come in, lets you choose
  fast-forward or a merge commit, and edit its message. An entry that cannot apply stays greyed,
  with its reason.
- Interactive rebase without a text editor: right click on a commit, or on a branch to rebase onto
  it, and the graph gives way to a plan of the commits. Reorder them by dragging or with ⌥↑ / ⌥↓,
  and pick, reword, edit, squash, fixup or drop each one (P R E S F D); squash and reword messages
  are written in place. The plan warns about commits already pushed, can move the other branches
  on these commits, and the rebase can stop on a commit to edit it.
- Tags: create one from a commit or a branch, annotated or lightweight, and push it at once; check
  it out, push it, or delete it here and on a remote, with *Undo*. Tags are sorted as versions and
  described in the commit details and on hover.
- Worktrees: list them in the side panel and open each one in its tab, create one from a branch or
  a commit, delete one (with a count of what would be lost) or clean up those whose folder is gone.
  A branch checked out in another worktree takes you there instead of failing.
- Submodules: see what each one needs (not initialized, other commit, modified, in conflict), open
  one in its tab, initialize or update them, add or remove one (with *Undo* until it is committed),
  and read a changed submodule as the commits it gained or lost. After a checkout, pull, merge or
  rebase, the submodules left behind are announced, or updated by themselves if you ask for it.
- Reflog: where HEAD or a branch has been, with the commits no branch holds any more. Create a
  branch on a lost commit, check it out, cherry-pick it, or put the current branch back on an entry
  (with *Undo*).
- Put the current branch back on any commit (right click): its changes stay staged, stay unstaged or
  leave the files, as with `git reset --soft`, `--mixed` or `--keep`. `--hard` is there too: it lists
  the files it erases, names apart the ones git would replace for good, and *Undo* brings the rest back.
- Undo the last commit from the graph: its files stay staged and its message comes back.
- Undo the last action, from its message or the *Repository* menu: a commit, an amend, a cherry-pick,
  a revert, a merge, a rebase, a branch put back, a branch deleted or a stash dropped. When a
  cherry-pick, a revert or a merge was already pushed, a revert is made instead.
- Delete a branch git thinks is not merged, after seeing the commits that only it keeps.
- Merges, rebases, cherry-picks and reverts stopped by conflicts: a banner to continue, skip a
  commit or abort, and a conflict editor on three columns, your work, the result and what comes in,
  with an arrow to take each side, keyboard shortcuts and columns that scroll together; or open the
  files in your own editor.
- Messages stacked at the bottom right, which leave by themselves; errors stay until closed.
- Hide branches or tags from the graph, or show only one (right click in the side panel);
  remembered for each repository.
- Select several commits with ⌘ click or ⇧ click, which follows the branch: cherry-pick or revert them
  in one go, squash, fixup or drop them through a plan already set, copy their SHAs or summaries, or
  compare two of them. A conflict on the way says how far the series is, and *Undo* takes it all back.
- Right click on a commit to copy its SHA, its summary or the name of its branches and tags.
- Commit details: author, committer, parents and changed files.
- Diff viewer with syntax highlighting for more than 30 languages (tree-sitter) and hunk-by-hunk
  navigation, unified or side by side with the changed words marked.
- Compare two commits, or a branch with the current branch (right click), with the list of
  changed files and their diffs.
- Several repositories in one window, one per tab; drag the tabs to reorder them, and find them
  again at the next launch.
- File history, following renames, and blame: who last changed each line, and in which commit.
- Open a changed file in your editor, or its folder in your terminal (right click).
- Terminals under the graph (⌃`), with your shell, in the folder of the repository: the graph follows
  what you do there, and a command goes on while the panel is closed.
- Search the history: by message, author or hash as you type, by a text the commits add or remove,
  or by file. Filters on author, dates, folder and current branch add up. Results come while the
  search runs, the other commits are dimmed, and the text is highlighted in the diff.
- Optional Author, Date and SHA columns (gear button, right click on the headers, or the
  *View* menu), remembered between launches.
- Columns that resize by dragging their edge, all along the list; a double click gives the first width
  back. In a narrow graph, the last branches pile up at its edge, down to a single line of commits.
- Zoom of the whole window with ⌘= / ⌘− / ⌘0 or ⌘ + scroll wheel.
- Three themes, each in light and dark: *Lagon*, see-through like a native Mac app, *Galet*, quiet and
  outlined, and *Récif*, with bold blocks of color. The transparency of the window can be set.
- Four short steps at the first launch: language, style, git and first repository. They ask for the name
  and email put on your commits only when git does not have them.
- Settings (⌘,) sorted by category: theme, light or dark, English or French, git, editor and terminal;
  changes apply at once.

## Status

Early days: **v0.27**. Changes are listed in [CHANGELOG.md](CHANGELOG.md). Fluxio is used daily on
macOS. On Linux and Windows it is new: the same tests run there, but it has been used less.

## Roadmap

The goal is a complete Git GUI. The first roadmap is done; the next steps will be listed here once
chosen.

Actions run your own `git`, so your hooks, configuration, keys and signatures apply as they do in a
terminal. You choose which `git` at the first launch, and can change it in Settings. The Mac app
comes with one, used when none is installed.

## Install on a Mac

For Macs with an Apple chip, macOS 15 or later. Fluxio uses your own `git` or, when
there is none, the one it comes with: nothing else to install.

1. Download `Fluxio-x.y.z-arm64.dmg` from the
   [latest release](https://github.com/suiXz/fluxio/releases/latest).
2. Open it and drag Fluxio into *Applications*.
3. Open Fluxio from there. macOS blocks it the first time and offers to move it to the Trash, because
   Fluxio is not registered with Apple, which takes a paid account. If you trust it, choose *Done*,
   go to *System Settings › Privacy & Security*, scroll down and choose *Open Anyway*
   ([Apple's explanation](https://support.apple.com/en-us/102445)).

To check the download first, compare the result of `shasum -a 256` on it with the `.sha256` file next
to it in the release.

*Fluxio › Install the fluxio Command…* adds the `fluxio` command to your terminal.

Fluxio looks for a new version once a day and tells you at the right of the tabs; nothing is installed
without your click. *Settings › General* can make it automatic, or stop it, and *Fluxio › Check for
Updates…* looks at once. The new version takes the place of the old one when you quit. Your tabs and your
settings stay.

**Used `make install` before?** That app is in `~/Applications`: delete it, then install the command
again from the menu, or you will have two copies of Fluxio that share their settings.

## Install on Linux

For a PC with an Intel or AMD processor and a system from 2022 or later (Ubuntu 22.04, Debian 12,
Fedora…) with a Vulkan driver, which desktops usually have. Fluxio uses the `git` of your system.

1. Download `Fluxio-x.y.z-x86_64.AppImage` from the
   [latest release](https://github.com/suiXz/fluxio/releases/latest). It is the whole app in one file:
   keep it where you want.
2. Make it executable: `chmod +x Fluxio-*.AppImage`, or in the properties of the file.
3. Open it. If your system says that FUSE is missing, install the `fuse3` package.

*Settings › General* adds Fluxio to the menu of your applications, and the `fluxio` command to your
terminal.

To check the download first, run `sha256sum --check Fluxio-*.sha256` next to it, with the `.sha256` file
of the release.

New versions come [as on a Mac](#install-on-a-mac): the new file takes the place of the old one, and the
menu and the command follow.

## Install on Windows

For Windows 10 or 11 with an Intel or AMD processor, and
[Git for Windows](https://git-scm.com/downloads/win).

1. Download `Fluxio-x.y.z-x64-setup.exe` from the
   [latest release](https://github.com/suiXz/fluxio/releases/latest).
2. Open it. Windows says that it does not know the app, because Fluxio is not signed yet. If you trust
   it, choose *More info*, then *Run anyway*. On a Windows 11 where *Smart App Control* is on, Windows
   blocks every app like this one, without a choice.
3. Choose *Install*. No administrator password is needed. The installer also adds the `fluxio` command to
   the terminals you open next.

To check the download first, compare the result of `certutil -hashfile Fluxio-x.y.z-x64-setup.exe SHA256`
with the `.sha256` file next to it in the release.

New versions come [as on a Mac](#install-on-a-mac). To remove Fluxio, use
*Settings › Apps* in Windows; your Fluxio settings stay.

## Install from source

For a Mac with an Intel chip, or to change Fluxio. Requirements: macOS,
[Rust through rustup](https://rustup.rs) (the exact version is pinned in `rust-toolchain.toml` and
installed automatically) and `git`.

```bash
git clone https://github.com/suiXz/fluxio.git
cd fluxio
make install
```

This builds Fluxio and installs:

- `~/Applications/Fluxio.app`, with its icon;
- a `fluxio` command in `~/.local/bin`.

Run `make install` again after pulling new changes.

| Launch | Opens |
|---|---|
| `fluxio` | The repository of the current folder, in a new window |
| `fluxio <path>` | That repository |
| Fluxio from the Dock or Finder | The tabs of the last session, or a welcome screen with recent repositories |

### Keyboard shortcuts

These are the keys of a Mac. On Linux and Windows, ⌘ is Ctrl, ⌥ is Alt and ⇧ is Shift: ⌘P is
Ctrl+P there, and Fluxio shows its shortcuts that way.

| Keys | Action |
|---|---|
| ↑ / ↓ (or K / J) | Previous / next commit |
| ⇧↑ / ⇧↓ | Select one commit more or less |
| ⌘ click, ⇧ click | Add or take out a commit, select up to a commit |
| ⌘P | Command palette: actions, branches and files (⌘↵: checkout or editor, Tab: more actions) |
| ⌘F | Search the history (Enter: search now, then next match; ↓ / ↑: next, previous) |
| ⌘⌥F | Filter branches and tags |
| ⌘J | Show or hide the branch panel |
| ⌘Y | Reflog |
| ⌃` | Open the terminal, go to it, close it |
| ⌘O | Open a repository in a tab |
| ⇧⌘O | Clone a repository |
| ⌘N | Start an empty repository |
| ⌘T | New tab, with the recent repositories |
| ⌘W / ⇧⌘W | Close the tab / the window |
| ⌃Tab / ⌃⇧Tab | Next / previous tab |
| ⌘1 to ⌘8, ⌘9 | Show a tab by its position, or the last one |
| ↑ / ↓, ⌥↑ / ⌥↓, P R E S F D, ↵ | In a rebase plan: choose a commit, move it, set its action, start |
| Esc | Close the rebase plan, the search, the blame, the diff, the conflict editor, the file history, the comparison or the newest message |
| ⌘= / ⌘− / ⌘0 | Zoom in / out / reset |
| ⌘↵ | Commit, from the message |
| ⌘C / ⌘A | In a diff or a blame: copy the selected text, select it all |
| ⌥↑ / ⌥↓, ⌥⌘← / ⌥⌘→, ⌥⌘B, ⌘S | In the conflict editor: previous / next conflict, take the left / right side, take both, save |
| ⌘, | Settings (theme, language, git, editor and terminal) |
| ⌘Q | Quit |

## Development

Install the extra tools once: `cargo install --locked cargo-deny cargo-insta`.

| Command | What it does |
|---|---|
| `make check` | Formatting, clippy, all tests and dependency licenses — run it before every commit |
| `make coverage` | Runs the tests with `cargo llvm-cov` and fails under 94 % of the lines (needs `cargo install cargo-llvm-cov` and `rustup component add llvm-tools-preview`) |
| `make linux` | The same checks in a Linux container (Docker or OrbStack) |
| `make demo` | Rebuilds the demo repository in `.demo/` |
| `make perf` | Times commit ordering and lane layout on 50,000 commits (release build) |
| `make dmg` | Builds the app and its disk image in `target/dist/` (macOS; needs `cargo install --locked cargo-about` and Python 3.9 or later) |
| `make appimage` | Builds the AppImage for Linux in `target/dist/`, in a container (Docker or OrbStack; needs `cargo install --locked cargo-about`) |
| `make setup` | Builds the installer for Windows in `target/dist/` (Windows, in Git Bash; needs GNU Make and `cargo install --locked cargo-about`) |
| `make graph REPO=… [ARGS="--limit N"]` | Prints a repository's graph as ASCII, with load times |
| `cargo run -p fluxio-app -- <path>` | Runs the app in development mode |

Some tests compare an ASCII drawing of the graph with a recorded snapshot. To create or update
one, run `cargo insta test`, review the differences with `cargo insta review`, and accept only
drawings that are right.

### Architecture

| Crate | Role |
|---|---|
| `fluxio-core` | Pure domain: commits, refs, commit ordering and lane layout. No I/O. |
| `fluxio-git` | Reads repositories with [gitoxide](https://github.com/GitoxideLabs/gitoxide), watches them for changes, and acts on them with the user's `git`. |
| `fluxio-app` | The desktop app, built with [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) and [GPUI Kit](https://github.com/longbridge/gpui-kit). |
| `fluxio-command` | The `fluxio` command of the Windows installer, which opens the app from a terminal. |
| `fluxio-terminal` | A shell and its screen: runs it, sends it keys and reads what it shows. Knows nothing about the UI. |
| `fluxio-testkit` | What the tests share: repositories, scripts used as programs and paths that work on every system. |

What macOS, Linux and Windows do differently is in the `host` module of `fluxio-git` and of `fluxio-app`. The
same tests run on the three systems; one is kept to a single system only when its feature is.

How the graph is laid out and drawn is explained in [docs/architecture/graphe.md](docs/architecture/graphe.md)
(in French).

## Translations

Every text of the interface lives in `crates/fluxio-app/locales/`, one flat file per language
(`en.yml`, `fr.yml`). To add a language:

1. Copy `en.yml` to `<code>.yml` and translate every value, keeping the `%{…}` placeholders.
2. In `crates/fluxio-app/src/settings.rs`, add a variant to `Language` and list it in
   `Language::ALL`. The compiler then asks for the rest: its code, its name written in that
   language, and whether its dates start with the day.
3. In `crates/fluxio-app/tests/i18n_keys.rs`, give `same_as_english` the keys whose text is
   rightly the same as in English.
4. Run `make check`: the tests fail if a text is missing or was left in English, or if the code
   uses a key that does not exist.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
