mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::model::merge_result::BlockState;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

pub struct Fixture {
    pub _dir: tempfile::TempDir,
    pub demo: PathBuf,
    pub handle: AnyWindowHandle,
    pub view: Entity<RepoView>,
}

/// `main` and `origin/main` both change `files` since they parted.
pub fn conflicting_on(demo: &Path, files: &[&str]) {
    git(
        demo,
        &["branch", "-q", "--set-upstream-to", "origin/main", "main"],
    );
    git(demo, &["config", "user.name", "Test"]);
    git(demo, &["config", "user.email", "test@example.test"]);
    let parent = demo.parent().unwrap();
    git(parent, &["clone", "-q", "origin.git", "other"]);
    let other = parent.join("other");
    for file in files {
        std::fs::write(other.join(file), "a\ntheirs\nc\n").unwrap();
        std::fs::write(demo.join(file), "a\nmine\nc\n").unwrap();
    }
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "Theirs"]);
    git(&other, &["push", "-q", "origin", "main"]);
    git(demo, &["add", "."]);
    git(demo, &["commit", "-q", "-m", "Mine"]);
}

pub fn open(cx: &mut TestAppContext, files: &[&str]) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    conflicting_on(&demo, files);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    // The pull stops on the conflicts and opens the list of files.
    fixture.click(cx, "pull");
    fixture
}

impl Fixture {
    pub fn reload(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    pub fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    pub fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    pub fn blocks(&self, cx: &mut TestAppContext) -> Vec<BlockState> {
        cx.read(|cx| self.view.read(cx).conflict_blocks())
    }

    pub fn text(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.read(|cx| self.view.read(cx).conflict_text(cx))
    }

    pub fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_file_in_conflict_opens_in_three_columns(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    assert_eq!(f.label(cx, "conflict-editor"), None);
    f.click(cx, ("unstaged-file", 0usize));
    assert_eq!(
        f.label(cx, "conflict-left-title").as_deref(),
        Some("main · Mine")
    );
    assert_eq!(
        f.label(cx, "conflict-right-title").as_deref(),
        Some("origin/main · Theirs")
    );
    let header = f.label(cx, "conflict-file").unwrap();
    assert_eq!(
        header,
        "README.md — Merge of origin/main into main — file 1 of 1 — 1 conflict left"
    );
}

#[gpui_kit::test]
fn the_banner_opens_the_first_file(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md", "NOTES.md"]);
    f.click(cx, "operation-resolve");
    let header = f.label(cx, "conflict-file").unwrap();
    assert!(header.starts_with("NOTES.md — "), "{header}");
    assert!(header.contains("file 1 of 2"), "{header}");
}

#[gpui_kit::test]
fn an_open_block_shows_the_original_text(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    assert_eq!(f.blocks(cx), [BlockState::Open]);
    // Both rewrote the whole README: it shows as it was before.
    let before = "# Demo\n\nA demo repository.\n";
    assert_eq!(f.text(cx).as_deref(), Some(before));
}

#[gpui_kit::test]
fn escape_closes_the_editor(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    assert!(f.label(cx, "conflict-editor").is_some());
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn the_editor_closes_when_the_merge_is_aborted(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, "operation-abort");
    assert_eq!(f.label(cx, "conflict-editor"), None);
}

#[gpui_kit::test]
fn the_editor_closes_when_the_file_is_resolved_elsewhere(cx: &mut TestAppContext) {
    let f = open(cx, &["README.md"]);
    f.click(cx, "operation-resolve");
    f.click(cx, ("stage-file", 0usize));
    assert_eq!(f.label(cx, "conflict-editor"), None);
}
