# Contributing to Fluxio

How to build and install Fluxio from its source is in [docs/install.md](docs/install.md#build-from-source).

## Commands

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

## Architecture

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
