#![cfg(unix)]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{menu_items, open_demo};
use fluxio_app::app_image;
use fluxio_app::command_line::{CommandLine, Installed, command_line, profile};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::host::desktop_menu::desktop_menu;
use fluxio_app::ui::actions::{InstallCommand, install_menus, register_app_actions};
use fluxio_app::ui::command_window::PROFILE_LINE;
use fluxio_app::ui::settings_window::open_settings;
use fluxio_git::programs::{GitPrograms, TerminalEnv};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, OperatingSystem, TestAppContext};

/// What carries the command: an app on macOS, a file on Linux.
#[derive(Clone, Copy, Debug)]
enum Kind {
    App,
    AppImage,
}

/// The app in `parent`, and its program.
fn app(parent: &Path) -> PathBuf {
    let contents = parent.join("Fluxio.app/Contents");
    fs::create_dir_all(contents.join("Resources")).unwrap();
    fs::write(contents.join("Resources/fluxio"), "#!/bin/sh\n").unwrap();
    contents.join("MacOS/fluxio")
}

/// A Fluxio that can install its command, in a home folder of its own.
struct Copy {
    kind: Kind,
    dir: tempfile::TempDir,
    command: CommandLine,
}

impl Copy {
    fn new(kind: Kind) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let command = command_of(kind, &dir.path().join("Applications"), dir.path());
        Self { kind, dir, command }
    }

    fn of_every_kind() -> [Self; 2] {
        [Kind::App, Kind::AppImage].map(Self::new)
    }

    /// The command of another Fluxio of the same user.
    fn other(&self) -> CommandLine {
        let parent = self.dir.path().join("Other");
        command_of(self.kind, &parent, self.dir.path())
    }

    fn write(&self, text: &[u8]) {
        fs::create_dir_all(self.command.folder()).unwrap();
        fs::write(self.command.link(), text).unwrap();
    }
}

fn command_of(kind: Kind, parent: &Path, home: &Path) -> CommandLine {
    let command = match kind {
        Kind::App => CommandLine::new(&app(parent), home),
        Kind::AppImage => {
            CommandLine::of_app_image(&parent.join("Fluxio-1.0.0-x86_64.AppImage"), home)
        }
    };
    command.expect("a command")
}

#[test]
fn a_program_out_of_an_app_has_no_command() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("target/debug/deps/fluxio");
    assert!(CommandLine::new(&program, dir.path()).is_none());
}

#[test]
fn an_app_image_put_in_the_place_of_the_command_is_the_command() {
    let home = Path::new("/home/alice");
    let file = home.join(".local/bin/fluxio");
    assert!(CommandLine::of_app_image(&file, home).is_none());
}

#[test]
fn installing_twice_then_removing() {
    for copy in Copy::of_every_kind() {
        assert_eq!(copy.command.installed(), Installed::Nothing);
        copy.command.install().unwrap();
        copy.command.install().unwrap();
        assert_eq!(copy.command.installed(), Installed::ThisApp);
        copy.command.remove().unwrap();
        assert_eq!(copy.command.installed(), Installed::Nothing);
    }
}

#[test]
fn the_command_of_another_fluxio_is_replaced() {
    for copy in Copy::of_every_kind() {
        let other = copy.other();
        other.install().unwrap();
        assert_eq!(copy.command.installed(), Installed::OtherApp);
        copy.command.install().unwrap();
        assert_eq!(copy.command.installed(), Installed::ThisApp);
        // The other one no longer removes it.
        other.remove().unwrap();
        assert_eq!(copy.command.installed(), Installed::ThisApp);
    }
}

#[test]
fn a_new_app_image_takes_the_command_over() {
    let copy = Copy::new(Kind::AppImage);
    copy.command.follow().unwrap();
    assert_eq!(
        copy.command.installed(),
        Installed::Nothing,
        "the user did not ask for it"
    );
    // The name given by a program that sorts AppImages.
    let renamed = copy.dir.path().join("AppImages/fluxio.appimage");
    let renamed = CommandLine::of_app_image(&renamed, copy.dir.path()).unwrap();
    renamed.install().unwrap();
    copy.command.follow().unwrap();
    assert_eq!(copy.command.installed(), Installed::ThisApp);
    copy.command.remove().unwrap();
    copy.write(b"something else");
    copy.command.follow().unwrap();
    assert_eq!(copy.command.installed(), Installed::Foreign);
}

#[test]
fn the_script_copied_by_older_versions_is_replaced() {
    let mac = Copy::new(Kind::App);
    mac.write(b"#!/usr/bin/env bash\n# Opens a repository in Fluxio: fluxio [path]\n");
    assert_eq!(mac.command.installed(), Installed::OtherApp);
    mac.command.install().unwrap();
    assert_eq!(mac.command.installed(), Installed::ThisApp);
}

#[test]
fn a_file_of_someone_else_is_kept() {
    for copy in Copy::of_every_kind() {
        // A program is not a text.
        for foreign in ["something else".as_bytes(), b"\x7fELF\xff\xfe\0"] {
            copy.write(foreign);
            assert_eq!(copy.command.installed(), Installed::Foreign);
            assert!(copy.command.install().is_err());
            copy.command.remove().unwrap();
            assert_eq!(fs::read(copy.command.link()).unwrap(), foreign);
        }
    }
}

#[test]
fn an_app_moved_by_macos_is_misplaced() {
    let dir = tempfile::tempdir().unwrap();
    let program = app(&dir.path().join("AppTranslocation/1234/d"));
    let moved = CommandLine::new(&program, dir.path()).unwrap();
    assert!(moved.is_app_misplaced());
    for copy in Copy::of_every_kind() {
        assert!(!copy.command.is_app_misplaced());
    }
}

#[test]
fn the_line_to_add_goes_where_the_shell_reads_it() {
    use OperatingSystem::{Linux, Mac};
    for (shell, on_mac, on_linux) in [
        ("/bin/zsh", "~/.zshrc", "~/.zshrc"),
        ("/usr/bin/bash", "~/.bash_profile", "~/.bashrc"),
        (
            "/opt/homebrew/bin/fish",
            "~/.config/fish/config.fish",
            "~/.config/fish/config.fish",
        ),
        // Unknown: the shell each system gives to a new user.
        ("", "~/.zshrc", "~/.bashrc"),
        ("/bin/dash", "~/.zshrc", "~/.bashrc"),
    ] {
        let shell = Path::new(shell);
        assert_eq!(profile(shell, Mac), on_mac, "{shell:?}");
        assert_eq!(profile(shell, Linux), on_linux, "{shell:?}");
    }
}

/// Opens the window of the command, with a terminal that looks in `path`.
fn open(
    cx: &mut TestAppContext,
    command: &CommandLine,
    path: &Path,
) -> (tempfile::TempDir, AnyWindowHandle) {
    let (dir, _demo, _main, _view) = open_demo(cx);
    let (command, path) = (command.clone(), path.as_os_str().to_owned());
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: std::sync::Arc::new(move |_| GitPrograms {
                lfs: None,
                env: TerminalEnv {
                    path: Some(path.clone()),
                    ..Default::default()
                },
                ..Default::default()
            }),
            check: std::sync::Arc::new(|_| None),
        });
        cx.set_global(command);
        cx.set_global(fluxio_app::git_choice::KnownGits::default());
        register_app_actions(cx);
        install_menus(cx);
        cx.dispatch_action(&InstallCommand);
    });
    cx.run_until_parked();
    let window = newest(cx);
    (dir, window)
}

/// The window opened last.
fn newest(cx: &mut TestAppContext) -> AnyWindowHandle {
    *cx.update(|cx| cx.windows()).last().unwrap()
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) {
    cx.update_window(window, |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
}

fn has(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(window, |_, window, _| window.try_find(id).is_some())
        .unwrap()
}

fn entry(cx: &mut TestAppContext) -> String {
    cx.update(|cx| menu_items(cx, "Fluxio"))
        .into_iter()
        .find(|item| item.contains("Command"))
        .expect("entry of the command")
}

#[gpui_kit::test]
fn the_window_installs_the_command_then_the_menu_removes_it(cx: &mut TestAppContext) {
    for copy in Copy::of_every_kind() {
        let (_dir, window) = open(cx, &copy.command, copy.command.folder());
        assert_eq!(entry(cx), "Install the fluxio Command…");
        click(cx, window, "command-install");
        assert_eq!(copy.command.installed(), Installed::ThisApp);
        assert!(!has(cx, window, "command-copy"));
        assert_eq!(entry(cx), "Remove the fluxio Command…");
        click(cx, window, "command-close");

        cx.update(|cx| cx.dispatch_action(&InstallCommand));
        cx.run_until_parked();
        let window = newest(cx);
        click(cx, window, "command-remove");
        assert_eq!(copy.command.installed(), Installed::Nothing);
        assert_eq!(entry(cx), "Install the fluxio Command…");
    }
}

#[gpui_kit::test]
fn a_terminal_that_looks_elsewhere_gets_the_line_to_add(cx: &mut TestAppContext) {
    for copy in Copy::of_every_kind() {
        let (_dir, window) = open(cx, &copy.command, Path::new("/usr/bin"));
        click(cx, window, "command-install");
        click(cx, window, "command-copy");
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some(PROFILE_LINE));
        click(cx, window, "command-close");
    }
}

#[gpui_kit::test]
fn a_foreign_file_cannot_be_replaced_from_the_window(cx: &mut TestAppContext) {
    for copy in Copy::of_every_kind() {
        copy.write(b"something else");
        let (_dir, window) = open(cx, &copy.command, Path::new("/usr/bin"));
        assert!(!has(cx, window, "command-install"));
        assert!(has(cx, window, "command-close"));
        click(cx, window, "command-close");
    }
}

#[gpui_kit::test]
fn the_settings_open_the_window_of_the_command(cx: &mut TestAppContext) {
    for copy in Copy::of_every_kind() {
        copy.command.install().unwrap();
        let (_dir, window) = open(cx, &copy.command, copy.command.folder());
        click(cx, window, "command-close");
        cx.update(open_settings);
        cx.run_until_parked();
        let settings = newest(cx);
        cx.update_window(settings, |_, window, _| {
            assert_eq!(window.find("settings-command").label(), Some("Remove…"));
        })
        .unwrap();
        click(cx, settings, "settings-command");
        let window = newest(cx);
        click(cx, window, "command-remove");
        assert_eq!(copy.command.installed(), Installed::Nothing);
        cx.update_window(settings, |_, window, _| window.remove_window())
            .unwrap();
    }
}

#[gpui_kit::test]
fn a_new_app_image_takes_over_from_the_one_before(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let start = |file: &str| {
        let file = home.path().join(file);
        cx.update(|cx| {
            app_image::start(&file, home.path(), |_| None, cx);
            (desktop_menu(cx).unwrap(), command_line(cx).unwrap())
        })
    };
    let (menu, command) = start("Fluxio-1.0.0-x86_64.AppImage");
    assert!(!menu.is_installed(), "the user did not ask for it");
    assert_eq!(command.installed(), Installed::Nothing);
    menu.install().unwrap();
    command.install().unwrap();
    let (menu, command) = start("Fluxio-1.1.0-x86_64.AppImage");
    assert!(menu.is_installed());
    assert_eq!(command.installed(), Installed::ThisApp);
    let entry = ".local/share/applications/io.github.suixz.fluxio.desktop";
    let entry = fs::read_to_string(home.path().join(entry)).unwrap();
    assert!(entry.contains("Fluxio-1.1.0"), "{entry}");
}
