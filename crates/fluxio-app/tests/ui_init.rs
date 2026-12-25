mod common;

use std::path::{Path, PathBuf};

use common::{git, open_test_window, with_git};
use fluxio_app::settings::Settings;
use fluxio_app::ui::workspace::{Unwatched, Workspace};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    settings: PathBuf,
    handle: AnyWindowHandle,
    workspace: Entity<Workspace>,
}

fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = fluxio_testkit::real_path(dir.path());
    let settings = root.join("settings");
    Settings::default().save(&settings).unwrap();
    cx.update(fluxio_app::ui::actions::bind_keys);
    cx.update(|cx| cx.set_global(Unwatched));
    let settings_dir = settings.clone();
    let (handle, workspace) = open_test_window(cx, |window, cx| {
        cx.new(|cx| Workspace::new(settings_dir, window, cx))
    });
    cx.update(with_git);
    cx.run_until_parked();
    Fixture {
        _dir: dir,
        root,
        settings,
        handle,
        workspace,
    }
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> String {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(id).label().unwrap_or_default().to_owned()
        })
        .unwrap()
    }

    fn type_in(&self, cx: &mut TestAppContext, field: &'static str, text: &str) {
        let select_all = match cfg!(target_os = "macos") {
            true => "cmd-a",
            false => "ctrl-a",
        };
        self.click(cx, field);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(select_all, cx);
            window.input(text, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn type_folder(&self, cx: &mut TestAppContext, folder: &Path) {
        self.type_in(cx, "init-folder", folder.to_str().unwrap());
    }
}

#[gpui_kit::test]
fn an_empty_repository_opens_once_made(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "new-repo");
    assert_eq!(f.label(cx, "prompt-title"), "New repository");
    let folder = f.root.join("a/notes");
    f.type_folder(cx, &folder);
    f.type_in(cx, "init-branch", "trunk");
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "empty-repo") && !f.shows(cx, "dialog"));
    assert_eq!(git(&folder, &["symbolic-ref", "HEAD"]), "refs/heads/trunk");
    assert_eq!(Settings::load(&f.settings).recent, [folder]);
    f.click(cx, "empty-add-remote");
    assert!(f.shows(cx, "remote-name"));
}

#[gpui_kit::test]
fn the_files_of_the_folder_are_told_and_kept(cx: &mut TestAppContext) {
    let f = open(cx);
    let folder = f.root.join("notes");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "a").unwrap();
    f.key(cx, "cmd-n");
    f.type_folder(cx, &folder);
    assert!(
        f.label(cx, "init-note")
            .starts_with("This folder is not empty")
    );
    std::fs::write(folder.join("b.txt"), "b").unwrap();
    f.type_folder(cx, &folder);
    assert!(f.label(cx, "init-note").contains("2 files or folders"));
    f.key(cx, "enter");
    assert!(f.shows(cx, "working-row") || f.shows(cx, "commit-list"));
    assert!(folder.join(".git").exists() && folder.join("a.txt").exists());
}

#[gpui_kit::test]
fn a_repository_already_there_is_opened(cx: &mut TestAppContext) {
    let f = open(cx);
    let folder = f.root.join("lib");
    std::fs::create_dir(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "first"]);
    f.click(cx, "new-repo");
    f.type_folder(cx, &folder.join("sub"));
    assert!(f.label(cx, "init-note").contains("inside the repository"));
    f.type_folder(cx, &folder);
    assert_eq!(
        f.label(cx, "init-note"),
        "This folder is a repository already."
    );
    assert_eq!(f.label(cx, "prompt-confirm"), "Open");
    assert!(!f.shows(cx, "init-branch"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "commit-list"));
}

#[gpui_kit::test]
fn what_cannot_be_made_is_refused(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click(cx, "new-repo");
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "dialog"), "no folder yet");
    f.type_in(cx, "init-folder", "notes");
    assert!(f.shows(cx, "init-error"));
    let file = f.root.join("file");
    std::fs::write(&file, "").unwrap();
    f.type_folder(cx, &file);
    assert_eq!(f.label(cx, "init-error"), "This is a file, not a folder.");
    f.type_folder(cx, &f.root.join("new"));
    f.type_in(cx, "init-branch", "a..b");
    assert_eq!(f.label(cx, "init-error"), "Git does not accept this name.");
    // Git itself cannot make a folder in a file.
    f.type_in(cx, "init-branch", "main");
    f.type_folder(cx, &file.join("sub"));
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "init-error"));
    f.key(cx, "escape");
    assert!(!f.shows(cx, "dialog"));
}

#[gpui_kit::test]
fn a_plain_folder_offers_to_become_a_repository(cx: &mut TestAppContext) {
    let f = open(cx);
    let plain = f.root.join("plain");
    std::fs::create_dir(&plain).unwrap();
    let open = |cx: &mut TestAppContext, path: &Path| {
        cx.update_window(f.handle, |_, window, cx| {
            f.workspace
                .update(cx, |workspace, cx| workspace.open_recent(path, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    open(cx, Path::new("/nonexistent/repo"));
    assert!(f.shows(cx, "welcome-error") && !f.shows(cx, "create-here"));
    open(cx, &plain);
    f.click(cx, "create-here");
    f.click(cx, "prompt-confirm");
    assert!(f.shows(cx, "empty-repo"));
    assert!(plain.join(".git").exists());
}
