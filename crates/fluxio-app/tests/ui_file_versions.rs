//! Taking a file as it is in a commit, from the side panel.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{git, open_repo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_git::GixRepository;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

const TAKE: &str = "Take This Version";
const BEFORE: &str = "Take the Version Before";

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn write(root: &Path, path: &str, content: &str) {
    std::fs::write(root.join(path), content).unwrap();
}

/// Rows, newest first: "delete", "rename", "change", "add".
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.name", "Dana"]);
    git(&repo, &["config", "user.email", "dana@example.test"]);
    let commit = |message: &str| {
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", message]);
    };
    write(&repo, "a.txt", "first\n");
    write(&repo, "gone.txt", "gone\n");
    write(&repo, "old.txt", "one\ntwo\nthree\n");
    commit("add");
    write(&repo, "a.txt", "second\n");
    commit("change");
    git(&repo, &["mv", "old.txt", "renamed.txt"]);
    commit("rename");
    git(&repo, &["rm", "-q", "gone.txt"]);
    commit("delete");
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    cx.update(with_git);
    Fixture {
        _dir: dir,
        repo,
        handle,
        view,
    }
}

impl Fixture {
    fn select(&self, cx: &mut TestAppContext, row: usize) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.select_row(row, cx)));
        cx.run_until_parked();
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

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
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

    fn choose(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, entry: &str) {
        self.right_click(cx, id);
        self.click_entry(cx, entry);
    }

    /// Reads the files again, whatever their rest.
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(60));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.repo.join(path)).unwrap()
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.repo, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }

    fn sha(&self, revision: &str) -> String {
        git(&self.repo, &["rev-parse", "--short=7", revision])
    }
}

#[gpui_kit::test]
fn an_old_version_is_taken_from_the_detail_of_a_commit(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 2);
    fixture.choose(cx, ("detail-file", 0usize), BEFORE);
    assert_eq!(fixture.read("a.txt"), "first\n");
    assert_eq!(fixture.status(), [" M a.txt"]);
    let sha = fixture.sha("HEAD~2");
    let text = format!("a.txt, as it was before {sha}. It is in “Unstaged”.");
    assert_eq!(fixture.label(cx, ("notification-text", 0usize)), Some(text));
}

#[gpui_kit::test]
fn a_version_like_the_last_commit_says_so(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 2);
    fixture.choose(cx, ("detail-file", 0usize), TAKE);
    assert_eq!(fixture.status(), Vec::<String>::new());
    assert_eq!(
        fixture.label(cx, ("notification-text", 0usize)).as_deref(),
        Some("a.txt is as in the last commit: there is nothing to commit.")
    );
}

#[gpui_kit::test]
fn a_deleted_file_comes_back_from_the_commit_that_deleted_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 0);
    fixture.right_click(cx, ("detail-file", 0usize));
    // Greyed: a click does nothing.
    fixture.click_entry(cx, "Take This Version — deleted by this commit");
    assert_eq!(fixture.status(), Vec::<String>::new());
    fixture.click_entry(cx, BEFORE);
    assert_eq!(fixture.read("gone.txt"), "gone\n");
    assert_eq!(fixture.status(), ["?? gone.txt"]);
}

#[gpui_kit::test]
fn a_renamed_file_comes_back_under_its_old_name(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 1);
    fixture.choose(cx, ("detail-file", 0usize), BEFORE);
    assert_eq!(fixture.status(), ["?? old.txt"]);
    let text = fixture.label(cx, ("notification-text", 0usize)).unwrap();
    assert!(
        text.ends_with("This name did not exist any more: it comes back as a new file."),
        "{text}"
    );
}

#[gpui_kit::test]
fn changes_go_to_a_stash_before_the_version_is_taken(cx: &mut TestAppContext) {
    let fixture = open(cx);
    write(&fixture.repo, "a.txt", "mine\n");
    fixture.reload(cx);
    fixture.select(cx, 2);
    fixture.choose(cx, ("detail-file", 0usize), BEFORE);
    assert_eq!(fixture.read("a.txt"), "mine\n");
    let sha = fixture.sha("HEAD~2");
    assert_eq!(
        fixture.label(cx, "prompt-title"),
        Some(format!("Take a.txt from before {sha}?"))
    );
    assert_eq!(
        fixture.label(cx, "prompt-text").as_deref(),
        Some("It has changes never committed (+1 −1). They can go to a stash first.")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.read("a.txt"), "first\n");
    let stashed = git(&fixture.repo, &["show", "stash@{0}:a.txt"]);
    assert_eq!(stashed, "mine");
}

#[gpui_kit::test]
fn changes_are_replaced_only_when_told_so(cx: &mut TestAppContext) {
    let fixture = open(cx);
    // Fluxio does not list an ignored file: git finds it.
    write(&fixture.repo, ".git/info/exclude", "gone.txt\n");
    write(&fixture.repo, "gone.txt", "mine\n");
    fixture.select(cx, 0);
    for button in ["prompt-cancel", "prompt-other"] {
        fixture.choose(cx, ("detail-file", 0usize), BEFORE);
        assert_eq!(fixture.read("gone.txt"), "mine\n");
        fixture.click(cx, button);
    }
    assert_eq!(fixture.read("gone.txt"), "gone\n");
    assert_eq!(git(&fixture.repo, &["stash", "list"]), "");
}

#[gpui_kit::test]
fn versions_are_taken_from_the_history_of_a_file(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 2);
    fixture.choose(cx, ("detail-file", 0usize), "File History");
    fixture.choose(cx, ("history-commit", 1usize), TAKE);
    assert_eq!(fixture.read("a.txt"), "first\n");
    git(&fixture.repo, &["checkout", "-q", "a.txt"]);

    fixture.select(cx, 1);
    fixture.choose(cx, ("detail-file", 0usize), "File History");
    fixture.choose(cx, ("history-commit", 0usize), BEFORE);
    assert_eq!(fixture.status(), ["?? old.txt"]);
}

#[gpui_kit::test]
fn versions_are_taken_from_both_sides_of_a_comparison(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.select(cx, 3);
    let sha = fixture.sha("HEAD~3");
    let entry = format!("Compare with {sha}");
    fixture.choose(cx, ("commit-row", 2usize), &entry);
    fixture.choose(cx, ("detail-file", 0usize), BEFORE);
    assert_eq!(fixture.read("a.txt"), "first\n");
    assert_eq!(
        fixture.label(cx, ("notification-text", 0usize)),
        Some(format!("a.txt, as it was in {sha}. It is in “Unstaged”."))
    );
}
