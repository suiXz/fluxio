//! The folders kept on the disk: their window, the reminder beside the branch, and the files left
//! out of the disk in a commit.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::{git, menu_items, open_repo, with_git};
use fluxio_app::ui::actions::install_menus;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

const FILES: [&str; 6] = [
    "app/main",
    "design/list",
    "design/photos/a",
    "design/videos/b",
    "docs/read",
    "root",
];

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext, chosen: Option<&[&str]>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = fluxio_testkit::real_path(dir.path());
    let root = base.join("site");
    for file in FILES {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "text\n").unwrap();
    }
    std::fs::write(root.join(".gitignore"), "*.env\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "first"]);
    if let Some(chosen) = chosen {
        git(
            &root,
            &[&["sparse-checkout", "set", "--cone"], chosen].concat(),
        );
    }
    let reader = Arc::new(GixRepository::open(&root).unwrap());
    let (handle, view) = open_repo(cx, reader, &root, &base.join("settings"));
    cx.update(with_git);
    Fixture {
        _dir: dir,
        root,
        handle,
        view,
    }
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn row(&self, cx: &mut TestAppContext, folder: &str) -> Option<String> {
        self.label(cx, named("folder", folder))
    }

    fn there(&self) -> Vec<&str> {
        let files = FILES.into_iter();
        files.filter(|file| self.root.join(file).exists()).collect()
    }

    fn ask(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.ask_folders(cx)));
        cx.run_until_parked();
    }

    /// Whether the menu of a file has an entry, which is then chosen.
    fn choose(&self, cx: &mut TestAppContext, id: ElementId, entry: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        let chosen = cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let Some(entry) = window.try_find_by_label(entry) else {
                return false;
            };
            let centre = entry.bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
            true
        });
        cx.run_until_parked();
        chosen.unwrap()
    }
}

fn named(kind: &str, path: &str) -> ElementId {
    ElementId::Name(format!("{kind}:{path}").into())
}

#[gpui_kit::test]
fn unticked_folders_leave_the_disk_and_a_reminder_shows(cx: &mut TestAppContext) {
    let f = open(cx, None);
    assert_eq!(f.label(cx, "folders-pill"), None);
    f.ask(cx);
    assert_eq!(
        f.label(cx, "prompt-title").as_deref(),
        Some("Git sparse-checkout of site")
    );
    assert_eq!(f.row(cx, "design").as_deref(), Some("☑ design, 3 files"));
    assert_eq!(f.row(cx, "design/photos"), None);
    std::fs::write(f.root.join("docs/read"), "changed\n").unwrap();
    f.reload(cx);
    f.click(cx, named("folder-open", "design"));
    f.click(cx, named("folder", "design/photos"));
    f.click(cx, named("folder", "app"));
    assert_eq!(f.row(cx, "design").as_deref(), Some("⊟ design, 3 files"));
    assert_eq!(f.row(cx, "app").as_deref(), Some("☐ app, 1 file"));
    assert_eq!(f.label(cx, "folders-count").as_deref(), Some("5 files"));
    f.click(cx, "prompt-confirm");
    f.reload(cx);
    let there = ["design/list", "design/videos/b", "docs/read", "root"];
    assert_eq!(f.there(), there);
    assert_eq!(f.label(cx, "prompt"), None);
    assert_eq!(
        f.label(cx, "folders-pill").as_deref(),
        Some("2 of 3 folders")
    );
    // The reminder opens the window again, on what is there.
    f.click(cx, "folders-pill");
    assert_eq!(
        f.row(cx, "design/photos").as_deref(),
        Some("☐ photos, 1 file")
    );
    f.click(cx, named("folder", "design"));
    f.click(cx, named("folder", "app"));
    f.click(cx, "prompt-confirm");
    f.reload(cx);
    assert_eq!(f.there(), FILES);
    assert_eq!(f.label(cx, "folders-pill"), None);
}

#[gpui_kit::test]
fn a_folder_with_changes_cannot_leave(cx: &mut TestAppContext) {
    let f = open(cx, None);
    std::fs::write(f.root.join("app/main"), "changed\n").unwrap();
    f.reload(cx);
    f.ask(cx);
    assert_eq!(f.row(cx, "app").as_deref(), Some("☑ app, 1 changed"));
    let held = f.label(cx, "folders-held").unwrap();
    assert!(held.starts_with("app has 1 changed file:"), "{held}");
    f.click(cx, named("folder", "app"));
    assert_eq!(f.row(cx, "app").as_deref(), Some("☑ app, 1 changed"));
    f.click(cx, "prompt-confirm");
    assert_eq!(f.label(cx, "prompt"), None, "nothing to do");
    // It changes once its folder is unticked: the window refuses.
    git(&f.root, &["checkout", "-q", "app/main"]);
    f.reload(cx);
    f.ask(cx);
    f.click(cx, named("folder", "app"));
    std::fs::write(f.root.join("app/main"), "changed\n").unwrap();
    f.reload(cx);
    f.click(cx, "prompt-confirm");
    assert!(f.root.join("app/main").exists());
    assert!(f.label(cx, "prompt").is_some());
}

#[gpui_kit::test]
fn ignored_files_that_git_would_delete_are_named_first(cx: &mut TestAppContext) {
    let f = open(cx, None);
    std::fs::write(f.root.join("app/secret.env"), "").unwrap();
    f.ask(cx);
    assert_eq!(f.label(cx, "folders-ignored"), None);
    assert_eq!(f.label(cx, "prompt-confirm").as_deref(), Some("Apply"));
    f.click(cx, named("folder", "app"));
    let told = f.label(cx, "folders-ignored").unwrap();
    assert!(told.ends_with("app/secret.env"), "{told}");
    let confirm = f.label(cx, "prompt-confirm");
    assert_eq!(confirm.as_deref(), Some("Apply and Delete Them"));
    cx.update_window(f.handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(
        f.root.join("app/secret.env").exists(),
        "only a click does it"
    );
    f.click(cx, "prompt-confirm");
    assert!(!f.root.join("app").exists());
}

#[gpui_kit::test]
fn a_file_left_out_offers_its_folder(cx: &mut TestAppContext) {
    let f = open(cx, Some(&["docs"]));
    f.click(cx, "all-files");
    cx.run_until_parked();
    f.click(cx, named("tree-folder", "design"));
    f.click(cx, named("tree-folder", "docs"));
    let entry = "Receive This Folder";
    assert!(!f.choose(cx, named("tree-file", "docs/read"), entry));
    cx.update_window(f.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    assert!(f.choose(cx, named("tree-file", "design/list"), entry));
    f.reload(cx);
    assert_eq!(f.there().len(), 5);
    assert_eq!(
        f.label(cx, "folders-pill").as_deref(),
        Some("2 of 3 folders")
    );
}

#[gpui_kit::test]
fn the_window_opens_from_the_menu_and_the_palette(cx: &mut TestAppContext) {
    let f = open(cx, None);
    cx.update(install_menus);
    let items = cx.update(|cx| menu_items(cx, "Repository"));
    assert!(
        items.contains(&"Git Sparse-Checkout…".to_owned()),
        "{items:?}"
    );
    let commands = cx.update(|cx| f.view.read(cx).commands());
    assert!(
        commands
            .iter()
            .any(|command| command.label == "Git Sparse-Checkout…")
    );
}
