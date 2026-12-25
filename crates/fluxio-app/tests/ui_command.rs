#![cfg(unix)]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{menu_items, open_demo};
use fluxio_app::command_line::{CommandLine, Installed};
use fluxio_app::git_choice::GitSearch;
use fluxio_app::ui::actions::{InstallCommand, install_menus, register_app_actions};
use fluxio_app::ui::command_window::PROFILE_LINE;
use fluxio_git::programs::{GitPrograms, TerminalEnv};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};

/// An app in `parent`, and its program.
fn app(parent: &Path) -> PathBuf {
    let contents = parent.join("Fluxio.app/Contents");
    fs::create_dir_all(contents.join("Resources")).unwrap();
    fs::write(contents.join("Resources/fluxio"), "#!/bin/sh\n").unwrap();
    contents.join("MacOS/fluxio")
}

struct Mac {
    dir: tempfile::TempDir,
    command: CommandLine,
}

impl Mac {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let program = app(&dir.path().join("Applications"));
        let command = CommandLine::new(&program, dir.path()).unwrap();
        Self { dir, command }
    }

    fn write(&self, text: &str) {
        fs::create_dir_all(self.command.folder()).unwrap();
        fs::write(self.command.link(), text).unwrap();
    }
}

#[test]
fn a_program_out_of_an_app_has_no_command() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("target/debug/deps/fluxio");
    assert!(CommandLine::new(&program, dir.path()).is_none());
}

#[test]
fn installing_twice_then_removing() {
    let mac = Mac::new();
    assert_eq!(mac.command.installed(), Installed::Nothing);
    mac.command.install().unwrap();
    mac.command.install().unwrap();
    assert_eq!(mac.command.installed(), Installed::ThisApp);
    mac.command.remove().unwrap();
    assert_eq!(mac.command.installed(), Installed::Nothing);
}

#[test]
fn the_command_of_another_fluxio_is_replaced() {
    let mac = Mac::new();
    let other = app(&mac.dir.path().join("Other"));
    let other = CommandLine::new(&other, mac.dir.path()).unwrap();
    other.install().unwrap();
    assert_eq!(mac.command.installed(), Installed::OtherApp);
    mac.command.install().unwrap();
    assert_eq!(mac.command.installed(), Installed::ThisApp);
    // The other one no longer removes it.
    other.remove().unwrap();
    assert_eq!(mac.command.installed(), Installed::ThisApp);
}

#[test]
fn the_script_copied_by_older_versions_is_replaced() {
    let mac = Mac::new();
    mac.write("#!/usr/bin/env bash\n# Opens a repository in Fluxio: fluxio [path]\n");
    assert_eq!(mac.command.installed(), Installed::OtherApp);
    mac.command.install().unwrap();
    assert_eq!(mac.command.installed(), Installed::ThisApp);
}

#[test]
fn a_file_of_someone_else_is_kept() {
    let mac = Mac::new();
    mac.write("something else");
    assert_eq!(mac.command.installed(), Installed::Foreign);
    assert!(mac.command.install().is_err());
    mac.command.remove().unwrap();
    assert_eq!(
        fs::read_to_string(mac.command.link()).unwrap(),
        "something else"
    );
}

#[test]
fn an_app_moved_by_macos_is_misplaced() {
    let dir = tempfile::tempdir().unwrap();
    let program = app(&dir.path().join("AppTranslocation/1234/d"));
    let moved = CommandLine::new(&program, dir.path()).unwrap();
    assert!(moved.is_app_misplaced());
    assert!(!Mac::new().command.is_app_misplaced());
}

/// Opens the window of the command, with a terminal that looks in `path`.
fn open(
    cx: &mut TestAppContext,
    command: &CommandLine,
    path: &Path,
) -> (tempfile::TempDir, AnyWindowHandle) {
    let (dir, _demo, main, _view) = open_demo(cx);
    let (command, path) = (command.clone(), path.as_os_str().to_owned());
    cx.update(|cx| {
        cx.set_global(GitSearch {
            find: std::sync::Arc::new(move |_| GitPrograms {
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
    let window = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != main)
        .expect("command window");
    (dir, window)
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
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
    let mac = Mac::new();
    let (_dir, window) = open(cx, &mac.command, mac.command.folder());
    assert_eq!(entry(cx), "Install the fluxio Command…");
    click(cx, window, "command-install");
    assert_eq!(mac.command.installed(), Installed::ThisApp);
    assert!(!has(cx, window, "command-copy"));
    assert_eq!(entry(cx), "Remove the fluxio Command…");
    click(cx, window, "command-close");

    cx.update(|cx| cx.dispatch_action(&InstallCommand));
    cx.run_until_parked();
    let window = *cx.update(|cx| cx.windows()).last().unwrap();
    click(cx, window, "command-remove");
    assert_eq!(mac.command.installed(), Installed::Nothing);
    assert_eq!(entry(cx), "Install the fluxio Command…");
}

#[gpui_kit::test]
fn a_terminal_that_looks_elsewhere_gets_the_line_to_add(cx: &mut TestAppContext) {
    let mac = Mac::new();
    let (_dir, window) = open(cx, &mac.command, Path::new("/usr/bin"));
    click(cx, window, "command-install");
    click(cx, window, "command-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(PROFILE_LINE));
}

#[gpui_kit::test]
fn a_foreign_file_cannot_be_replaced_from_the_window(cx: &mut TestAppContext) {
    let mac = Mac::new();
    mac.write("something else");
    let (_dir, window) = open(cx, &mac.command, Path::new("/usr/bin"));
    assert!(!has(cx, window, "command-install"));
    assert!(has(cx, window, "command-close"));
}
