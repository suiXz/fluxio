//! Ignoring a new file from its menu, and taking it back.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::ChangeArea;
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Unstaged files: "a.txt" changed, "build/one.log" and "build/two.log" new.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("build")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    std::fs::write(repo.join("a.txt"), "first\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "add"]);
    std::fs::write(repo.join("a.txt"), "second\n").unwrap();
    for name in ["one.log", "two.log"] {
        std::fs::write(repo.join("build").join(name), "x\n").unwrap();
    }
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    let fixture = Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    };
    fixture.click(cx, "working-row");
    fixture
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

    fn right_click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click_entry(&self, cx: &mut TestAppContext, entry: &str) {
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

    fn ignored(&self) -> Option<String> {
        std::fs::read_to_string(self.repo.join(".gitignore")).ok()
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.repo, &["status", "--porcelain", "-uall"]);
        status.lines().map(|line| line[3..].to_owned()).collect()
    }
}

#[gpui_kit::test]
fn a_new_file_is_ignored_then_taken_back(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.right_click(cx, ("unstaged-file", 1usize));
    fixture.click_entry(cx, "Ignore");
    fixture.click_entry(cx, "This File");
    assert_eq!(fixture.ignored().as_deref(), Some("/build/one.log\n"));
    assert_eq!(fixture.status(), ["a.txt", ".gitignore", "build/two.log"]);
    let text = fixture.label(cx, ("notification-text", 0usize)).unwrap();
    assert!(text.starts_with("/build/one.log is ignored"), "{text}");
    fixture.click(cx, ("notification-rule-back", 0usize));
    assert_eq!(fixture.ignored(), None);
    assert_eq!(
        fixture.status(),
        ["a.txt", "build/one.log", "build/two.log"]
    );
}

#[gpui_kit::test]
fn its_kind_or_its_folder_can_be_ignored(cx: &mut TestAppContext) {
    for (entry, line) in [
        (".log Files", "*.log\n"),
        ("The build/ Folder", "/build/\n"),
    ] {
        let fixture = open(cx);
        fixture.right_click(cx, ("unstaged-file", 1usize));
        fixture.click_entry(cx, "Ignore");
        fixture.click_entry(cx, entry);
        assert_eq!(fixture.ignored().as_deref(), Some(line));
        assert_eq!(fixture.status(), ["a.txt", ".gitignore"]);
    }
}

#[gpui_kit::test]
fn a_gitignore_changed_since_is_left_alone(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.right_click(cx, ("unstaged-file", 1usize));
    fixture.click_entry(cx, "Ignore");
    fixture.click_entry(cx, "This File");
    std::fs::write(fixture.repo.join(".gitignore"), "mine\n").unwrap();
    fixture.click(cx, ("notification-rule-back", 0usize));
    assert_eq!(fixture.ignored().as_deref(), Some("mine\n"));
    assert_eq!(
        fixture.label(cx, ("notification-title", 1usize)).as_deref(),
        Some("The undo failed")
    );
}

#[gpui_kit::test]
fn only_a_new_file_alone_can_be_ignored(cx: &mut TestAppContext) {
    let fixture = open(cx);
    let offered = |cx: &mut TestAppContext, index: usize| {
        fixture.right_click(cx, ("unstaged-file", index));
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label("Ignore").is_some()
        })
        .unwrap()
    };
    assert!(!offered(cx, 0), "git follows it");
    cx.simulate_keystrokes(fixture.handle, "escape");
    assert!(offered(cx, 1));
    cx.simulate_keystrokes(fixture.handle, "escape");
    cx.update(|cx| {
        fixture.view.update(cx, |view, cx| {
            view.toggle_staged(ChangeArea::Unstaged, "build/one.log", cx)
        })
    });
    cx.run_until_parked();
    fixture.right_click(cx, ("staged-file", 0usize));
    let staged = cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find_by_label("Ignore").is_some()
    });
    assert!(!staged.unwrap());
}
