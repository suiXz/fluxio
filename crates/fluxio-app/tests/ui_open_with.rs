mod common;

use std::path::{Path, PathBuf};

use common::apps::Computer;
use common::{as_if_on, choose_in_menu, git, open_repo};
use fluxio_app::host::System;
use fluxio_app::open_with::{AppKind, app_choices, change_app, containing_folder, working_file};
use fluxio_app::ui::settings_window::open_settings;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, MouseButton, OperatingSystem, TestAppContext};

/// Runs these checks on a computer of each system.
macro_rules! on_every_system {
    ($($check:ident),* $(,)?) => {
        on_every_system!(mac Mac $($check)*);
        on_every_system!(linux Linux $($check)*);
        on_every_system!(windows Windows $($check)*);
    };
    ($module:ident $system:ident $($check:ident)*) => {
        mod $module {
            use super::*;
            $(
                #[gpui_kit::test]
                fn $check(cx: &mut TestAppContext) {
                    as_if_on(cx, OperatingSystem::$system);
                    super::$check(cx, System::$system);
                }
            )*
        }
    };
}

on_every_system![
    the_file_opens_in_the_editor_and_its_folder_in_the_terminal,
    a_file_gone_from_the_disk_only_opens_its_closest_folder,
    the_applications_chosen_in_settings_are_used_while_installed,
    nothing_is_offered_without_a_known_application,
    any_application_can_be_picked_as_the_editor,
    cancelling_or_picking_something_else_keeps_the_editor,
];

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    computer: Computer,
}

/// A repository whose only commit adds `src/app.sh`, on a computer with these applications.
fn open(cx: &mut TestAppContext, system: System, apps: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let computer = Computer::new(cx, system, &dir.path().join("Applications"), apps);
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let repo = fluxio_testkit::real_path(&repo);
    std::fs::write(repo.join("src/app.sh"), "echo\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "Add app"]);
    let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, _) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    Fixture {
        dir,
        repo,
        handle,
        computer,
    }
}

impl Fixture {
    /// Entries of the menu opened on the first file; clicks the one named `choice`.
    fn menu(&self, cx: &mut TestAppContext, choice: Option<&str>) -> Vec<String> {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(("detail-file", 0usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        let entries = cx
            .update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                if let Some(choice) = choice {
                    let centre = window.find_by_label(choice).bounds().center();
                    window.pointer_move(centre, None, cx);
                    window.pointer_down(centre, MouseButton::Left, cx);
                    window.pointer_up(centre, MouseButton::Left, cx);
                }
                window
                    .elements()
                    .iter()
                    .filter_map(|e| e.label().map(str::to_owned))
                    .filter(|label| label.starts_with("Open "))
                    .collect()
            })
            .unwrap();
        cx.run_until_parked();
        entries
    }

    fn close_menu(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| window.press("escape", cx))
            .unwrap();
        cx.run_until_parked();
    }
}

fn opened(app: &str, path: PathBuf) -> (String, PathBuf) {
    (app.to_owned(), path)
}

fn open_folder_in(terminal: &str) -> String {
    format!("Open Folder in {terminal}")
}

fn the_file_opens_in_the_editor_and_its_folder_in_the_terminal(
    cx: &mut TestAppContext,
    system: System,
) {
    let fixture = open(cx, system, &["Zed"]);
    let [terminal, _] = fixture.computer.terminals();
    fixture.computer.install(terminal);
    fixture.menu(cx, Some("Open in Zed"));
    fixture.menu(cx, Some(&open_folder_in(terminal)));
    // The separators of the computer that runs the test.
    let file = fixture.repo.join("src").join("app.sh");
    assert_eq!(
        fixture.computer.opened(),
        [
            opened("Zed", file),
            opened(terminal, fixture.repo.join("src")),
        ]
    );
}

fn a_file_gone_from_the_disk_only_opens_its_closest_folder(
    cx: &mut TestAppContext,
    system: System,
) {
    let fixture = open(cx, system, &["Zed"]);
    let [terminal, _] = fixture.computer.terminals();
    fixture.computer.install(terminal);
    std::fs::remove_dir_all(fixture.repo.join("src")).unwrap();
    fixture.menu(cx, Some("Open in Zed"));
    assert!(fixture.computer.opened().is_empty());
    fixture.close_menu(cx);
    fixture.menu(cx, Some(&open_folder_in(terminal)));
    assert_eq!(
        fixture.computer.opened(),
        [opened(terminal, fixture.repo.clone())]
    );
}

fn the_applications_chosen_in_settings_are_used_while_installed(
    cx: &mut TestAppContext,
    system: System,
) {
    let fixture = open(cx, system, &["PhpStorm", "Zed"]);
    let [first, terminal] = fixture.computer.terminals();
    fixture.computer.install(first);
    fixture.computer.install(terminal);
    let folder_entry = open_folder_in(terminal);
    assert_eq!(
        fixture.menu(cx, None),
        ["Open in PhpStorm".to_owned(), open_folder_in(first)]
    );
    fixture.close_menu(cx);
    cx.update(|cx| {
        change_app(AppKind::Editor, "Zed", cx);
        change_app(AppKind::Terminal, terminal, cx);
    });
    assert_eq!(fixture.menu(cx, None), ["Open in Zed", &folder_entry]);
    fixture.close_menu(cx);
    fixture.computer.uninstall("Zed");
    assert_eq!(fixture.menu(cx, None), ["Open in PhpStorm", &folder_entry]);
}

fn nothing_is_offered_without_a_known_application(cx: &mut TestAppContext, system: System) {
    let fixture = open(cx, system, &["Calculator"]);
    assert!(fixture.menu(cx, None).is_empty());
}

impl Fixture {
    /// Picks `path` with "Other…" in the Editor setting, which shows `current`; gives its window.
    fn pick_other_editor(
        &self,
        cx: &mut TestAppContext,
        current: &str,
        path: Option<PathBuf>,
    ) -> AnyWindowHandle {
        cx.update(open_settings);
        cx.run_until_parked();
        let settings = cx
            .update(|cx| cx.windows())
            .into_iter()
            .find(|window| *window != self.handle)
            .expect("settings window");
        cx.update_window(settings, |_, window, cx| {
            window.render_frame(cx);
            window.click(("settings-page", 3usize), cx);
            window.render_frame(cx);
            assert_eq!(window.find("settings-editor").label(), Some(current));
        })
        .unwrap();
        choose_in_menu(cx, settings, "settings-editor", "Other…");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|options| {
            assert!(options.files && !options.directories && !options.multiple);
            path.map(|path| vec![path])
        });
        cx.run_until_parked();
        settings
    }
}

fn any_application_can_be_picked_as_the_editor(cx: &mut TestAppContext, system: System) {
    // Nothing is known on this computer: picking one is the only way.
    let fixture = open(cx, system, &["Calculator"]);
    let tools = fixture.dir.path().join("Tools");
    let custom = fixture.computer.make_app(&tools, "My Editor");
    let settings = fixture.pick_other_editor(cx, "None found", Some(custom.clone()));
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("settings-editor").label(), Some("My Editor"));
    })
    .unwrap();
    let choices = |cx: &mut TestAppContext| {
        let apps = cx.update(|cx| app_choices(AppKind::Editor, cx)).into_iter();
        apps.map(|app| app.name).collect::<Vec<_>>()
    };
    assert_eq!(choices(cx), ["My Editor"]);
    fixture.menu(cx, Some("Open in My Editor"));
    let file = fixture.repo.join("src").join("app.sh");
    assert_eq!(fixture.computer.opened(), [opened("My Editor", file)]);
    // Gone, it leaves its place to the first known one.
    std::fs::remove_dir_all(tools).unwrap();
    fixture.computer.install("Zed");
    assert_eq!(fixture.menu(cx, None), ["Open in Zed"]);
    assert_eq!(choices(cx), ["Zed"]);
}

fn cancelling_or_picking_something_else_keeps_the_editor(cx: &mut TestAppContext, system: System) {
    let fixture = open(cx, system, &["PhpStorm", "Zed"]);
    cx.update(|cx| change_app(AppKind::Editor, "Zed", cx));
    let folder = fixture.repo.join("src");
    for picked in [None, Some(folder)] {
        fixture.pick_other_editor(cx, "Zed", picked);
    }
    assert_eq!(fixture.menu(cx, None), ["Open in Zed"]);
}

#[test]
fn a_path_leaving_the_repository_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(dir.path().join("secret"), "").unwrap();
    std::fs::write(root.join("src/a"), "").unwrap();
    let absolute = dir.path().join("secret");
    assert_eq!(working_file(&root, "src/a"), Some(root.join("src/a")));
    for path in ["../secret", "src/../../secret", absolute.to_str().unwrap()] {
        assert_eq!(working_file(&root, path), None, "{path}");
        assert_eq!(containing_folder(&root, path), root, "{path}");
    }
    assert_eq!(working_file(&root, "src"), None, "a folder is not a file");
    assert_eq!(containing_folder(&root, "a"), root);
    assert_eq!(containing_folder(&root, "gone/deep/a"), Path::new(&root));
}
