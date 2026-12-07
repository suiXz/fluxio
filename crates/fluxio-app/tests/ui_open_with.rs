mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::{git, open_repo};
use fluxio_app::open_with::{AppKind, OpenWith, change_app, containing_folder, working_file};
use fluxio_app::ui::settings_window::open_settings;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, MouseButton, TestAppContext};

type Opened = Rc<RefCell<Vec<(String, PathBuf)>>>;

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    /// Application name and path of everything opened.
    opened: Opened,
}

/// A repository whose only commit adds `src/app.sh`, on a computer with these applications.
fn open(cx: &mut TestAppContext, apps: &[&str]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Applications");
    for app in apps {
        std::fs::create_dir_all(folder.join(format!("{app}.app"))).unwrap();
    }
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let repo = repo.canonicalize().unwrap();
    std::fs::write(repo.join("src/app.sh"), "echo\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "Add app"]);

    let opened = Opened::default();
    let record = opened.clone();
    cx.update(|cx| {
        cx.set_global(OpenWith {
            folders: vec![folder],
            open: Rc::new(move |app, target, _| {
                let name = app.file_stem().unwrap().to_string_lossy().into_owned();
                record.borrow_mut().push((name, target.to_path_buf()));
            }),
        })
    });
    let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, _) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    Fixture {
        _dir: dir,
        repo,
        handle,
        opened,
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
}

fn opened(app: &str, path: PathBuf) -> (String, PathBuf) {
    (app.to_owned(), path)
}

#[gpui_kit::test]
fn the_file_opens_in_the_editor_and_its_folder_in_the_terminal(cx: &mut TestAppContext) {
    let fixture = open(cx, &["Zed", "iTerm"]);
    fixture.menu(cx, Some("Open in Zed"));
    fixture.menu(cx, Some("Open Folder in iTerm"));
    assert_eq!(
        *fixture.opened.borrow(),
        [
            opened("Zed", fixture.repo.join("src/app.sh")),
            opened("iTerm", fixture.repo.join("src")),
        ]
    );
}

#[gpui_kit::test]
fn a_file_gone_from_the_disk_only_opens_its_closest_folder(cx: &mut TestAppContext) {
    let fixture = open(cx, &["Zed", "iTerm"]);
    std::fs::remove_dir_all(fixture.repo.join("src")).unwrap();
    fixture.menu(cx, Some("Open in Zed"));
    assert!(fixture.opened.borrow().is_empty());
    cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    fixture.menu(cx, Some("Open Folder in iTerm"));
    assert_eq!(
        *fixture.opened.borrow(),
        [opened("iTerm", fixture.repo.clone())]
    );
}

#[gpui_kit::test]
fn the_applications_chosen_in_settings_are_used_while_installed(cx: &mut TestAppContext) {
    let fixture = open(cx, &["PhpStorm", "Zed", "iTerm", "Ghostty"]);
    cx.update(|cx| {
        change_app(AppKind::Editor, "Zed", cx);
        change_app(AppKind::Terminal, "Ghostty", cx);
    });
    assert_eq!(
        fixture.menu(cx, None),
        ["Open in Zed", "Open Folder in Ghostty"]
    );
    cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    let folder = fixture._dir.path().join("Applications");
    std::fs::remove_dir(folder.join("Zed.app")).unwrap();
    assert_eq!(
        fixture.menu(cx, None),
        ["Open in PhpStorm", "Open Folder in Ghostty"]
    );
}

#[gpui_kit::test]
fn nothing_is_offered_without_a_known_application(cx: &mut TestAppContext) {
    let fixture = open(cx, &["Calculator"]);
    assert!(fixture.menu(cx, None).is_empty());
}

/// Clicks the centre of the element whose accessible name is `label`.
fn click_label(cx: &mut TestAppContext, handle: AnyWindowHandle, label: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let centre = window.find_by_label(label).bounds().center();
        window.pointer_move(centre, None, cx);
        window.pointer_down(centre, MouseButton::Left, cx);
        window.pointer_up(centre, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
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
        click_label(cx, settings, &format!("Editor: {current}"));
        click_label(cx, settings, "Other…");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|options| {
            assert!(options.files && !options.directories && !options.multiple);
            path.map(|path| vec![path])
        });
        cx.run_until_parked();
        settings
    }
}

#[gpui_kit::test]
fn any_application_can_be_picked_as_the_editor(cx: &mut TestAppContext) {
    let fixture = open(cx, &["Zed"]);
    let custom = fixture._dir.path().join("Tools/My Editor.app");
    std::fs::create_dir_all(&custom).unwrap();
    let settings = fixture.pick_other_editor(cx, "Zed", Some(custom.clone()));
    cx.update_window(settings, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find_by_label("Editor: My Editor").is_some());
    })
    .unwrap();
    fixture.menu(cx, Some("Open in My Editor"));
    assert_eq!(
        *fixture.opened.borrow(),
        [opened("My Editor", fixture.repo.join("src/app.sh"))]
    );
    std::fs::remove_dir(custom).unwrap();
    assert_eq!(fixture.menu(cx, None), ["Open in Zed"]);
}

#[gpui_kit::test]
fn cancelling_or_picking_something_else_keeps_the_editor(cx: &mut TestAppContext) {
    let fixture = open(cx, &["PhpStorm", "Zed"]);
    cx.update(|cx| change_app(AppKind::Editor, "Zed", cx));
    let script = fixture.repo.join("src/app.sh");
    for picked in [None, Some(script)] {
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
