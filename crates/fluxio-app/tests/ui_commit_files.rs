//! All the files of a commit, in the side panel, and one of them as it was.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn write(root: &Path, path: &str, content: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

/// The last commit only changes `README.md`; the panel shows all its files.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    write(&repo, "README.md", b"one\n");
    write(&repo, "docs/guide/start.md", b"start\n");
    write(&repo, "src/main.rs", b"fn main() {}\n");
    write(&repo, "src/ui/row.rs", b"row\n");
    write(&repo, "logo.png", b"\0\x01png");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    write(&repo, "README.md", b"two\n");
    git(&repo, &["commit", "-q", "-a", "-m", "second"]);
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    let fixture = Fixture { dir, handle, view };
    fixture.click(cx, "all-files");
    fixture
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn choose(&self, cx: &mut TestAppContext, id: &'static str, entry: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(entry).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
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

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn folders_are_read_when_they_are_opened(cx: &mut TestAppContext) {
    let fixture = open(cx);
    assert!(fixture.label(cx, "tree-file:README.md").is_some());
    assert!(fixture.label(cx, "tree-folder:docs/guide").is_some());
    assert_eq!(fixture.label(cx, "tree-file:src/main.rs"), None);
    fixture.click(cx, "tree-folder:src");
    assert!(fixture.label(cx, "tree-file:src/main.rs").is_some());
    assert_eq!(fixture.label(cx, "tree-file:src/ui/row.rs"), None);
    fixture.click(cx, "tree-folder:src/ui");
    assert!(fixture.label(cx, "tree-file:src/ui/row.rs").is_some());
    fixture.click(cx, "tree-folder:src");
    assert_eq!(fixture.label(cx, "tree-file:src/main.rs"), None);
    fixture.click(cx, "changed-files");
    assert_eq!(fixture.label(cx, "tree-file:README.md"), None);
    assert_eq!(
        fixture.label(cx, ("detail-file", 0usize)).as_deref(),
        Some("README.md")
    );
}

#[gpui_kit::test]
fn a_filter_searches_every_folder(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.click(cx, "commit-files-filter");
    fixture.type_text(cx, "ROW");
    assert!(fixture.label(cx, "tree-file:src/ui/row.rs").is_some());
    assert_eq!(fixture.label(cx, "tree-file:README.md"), None);
    fixture.type_text(cx, "x");
    assert_eq!(
        fixture.label(cx, "commit-files-note").as_deref(),
        Some("No file has this name.")
    );
}

#[gpui_kit::test]
fn a_file_is_shown_as_it_was_in_the_commit(cx: &mut TestAppContext) {
    let fixture = open(cx);
    write(&fixture.dir.path().join("repo"), "src/main.rs", b"now\n");
    fixture.click(cx, "tree-folder:src");
    fixture.click(cx, "tree-file:src/main.rs");
    assert_eq!(
        fixture.label(cx, ("blame-line", 0usize)).as_deref(),
        Some("fn main() {}")
    );
    assert_eq!(fixture.label(cx, ("blame-origin", 0usize)), None);
    fixture.click(cx, "content-blame");
    assert_eq!(
        fixture.label(cx, ("blame-origin", 0usize)).as_deref(),
        Some("first")
    );
    fixture.click(cx, "blame-close");
    assert_eq!(fixture.label(cx, "blame-view"), None, "back to the graph");
    fixture.click(cx, "tree-file:logo.png");
    assert_eq!(
        fixture.label(cx, "blame-message").as_deref(),
        Some("Binary file: nothing to read here.")
    );
}

#[gpui_kit::test]
fn a_file_is_taken_back_or_copied_elsewhere(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let repo = fixture.dir.path().join("repo");
    std::fs::remove_file(repo.join("logo.png")).unwrap();
    fixture.choose(cx, "tree-file:logo.png", "Take This Version");
    assert_eq!(std::fs::read(repo.join("logo.png")).unwrap(), b"\0\x01png");
    let copy = fixture.dir.path().join("copy.png");
    fixture.choose(cx, "tree-file:logo.png", "Save a Copy…");
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    assert_eq!(std::fs::read(copy).unwrap(), b"\0\x01png");
    assert!(cx.update(|cx| fixture.view.read(cx).detail().is_some()));
}

#[gpui_kit::test]
fn a_file_is_compared_with_the_one_on_disk(cx: &mut TestAppContext) {
    let fixture = open(cx);
    write(&fixture.dir.path().join("repo"), "README.md", b"now\n");
    let diff = |cx: &mut TestAppContext| {
        cx.update(|cx| fixture.view.read(cx).diff_path().map(str::to_owned))
    };
    fixture.choose(
        cx,
        "tree-file:README.md",
        "Compare with Uncommitted Changes",
    );
    assert_eq!(diff(cx).as_deref(), Some("README.md"));
    fixture.choose(cx, "tree-file:logo.png", "Compare with Uncommitted Changes");
    assert_eq!(diff(cx), None);
    let said = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(said.as_deref(), Some("No differences"));
}
