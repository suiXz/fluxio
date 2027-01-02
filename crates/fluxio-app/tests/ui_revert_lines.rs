//! Reverting a hunk or some lines from the diff of an older commit.

mod common;

use std::sync::Arc;

use common::{git, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::CommitId;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
    second: CommitId,
}

const LINES: usize = 40;

/// Thirty lines and more, where the fifth and the thirtieth may say something else.
fn text(fifth: &str, thirtieth: &str) -> String {
    let line = |i: usize| match i {
        5 => format!("{fifth}\n"),
        30 => format!("{thirtieth}\n"),
        _ => format!("line {i}\n"),
    };
    (1..=LINES).map(line).collect()
}

/// Shows the diff of the second of three commits; `last` is the file in the third.
fn open(cx: &mut TestAppContext, last: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (i, text) in [text("five", "thirty"), text("FIVE", "THIRTY"), last.into()]
        .iter()
        .enumerate()
    {
        std::fs::write(dir.path().join("file.txt"), text).unwrap();
        std::fs::write(dir.path().join("count.txt"), format!("{i}\n")).unwrap();
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", "A change"]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let settings = dir.path().join(".git/settings");
    let (handle, view) = open_repo(cx, reader, dir.path(), &settings);
    cx.update(common::with_git);
    cx.update(fluxio_app::git_choice::search_again);
    cx.run_until_parked();
    let second = git(dir.path(), &["rev-parse", "HEAD~1"]);
    let fixture = Fixture {
        dir,
        handle,
        view,
        second: CommitId::new(second.trim()),
    };
    fixture.open_second(cx);
    fixture
}

impl Fixture {
    fn open_second(&self, cx: &mut TestAppContext) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view.update(cx, |view, cx| {
                let row = view.snapshot().unwrap().row_of(&self.second);
                view.select_row(row.unwrap(), cx);
                view.open_diff("file.txt".into(), window, cx);
            });
        })
        .unwrap();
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

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("file.txt")).unwrap()
    }

    fn status(&self) -> String {
        git(self.dir.path(), &["status", "--porcelain"])
    }
}

#[gpui_kit::test]
fn a_hunk_of_an_older_commit_goes_back_unstaged(cx: &mut TestAppContext) {
    let last = format!("line 0\n{}", text("FIVE", "THIRTY"));
    let f = open(cx, &last);
    let button = f.label(cx, ("take-hunk", 0usize));
    assert_eq!(button.as_deref(), Some("Revert hunk"));
    assert_eq!(f.label(cx, ("discard-hunk", 0usize)), None);
    f.click(cx, ("take-hunk", 0usize));
    assert_eq!(f.file(), last.replace("FIVE", "five"));
    assert_eq!(f.status(), " M file.txt");
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Reverted"));
    let text = f.label(cx, ("notification-text", 0usize)).unwrap();
    assert!(text.starts_with("A hunk of file.txt"), "{text}");

    f.click(cx, ("notification-undo", 0usize));
    assert_eq!(f.file(), last);
    let title = f.label(cx, ("notification-title", 1usize));
    assert_eq!(title.as_deref(), Some("Revert undone"));
}

#[gpui_kit::test]
fn the_selected_lines_go_back_and_are_shown(cx: &mut TestAppContext) {
    let f = open(cx, &text("FIVE", "THIRTY"));
    cx.update(|cx| {
        f.view.update(cx, |view, cx| {
            let hunk = &view.diff_document().unwrap().diff.hunks[1];
            let added = hunk.lines.iter().position(|l| l.content == "THIRTY");
            view.select_line((1, added.unwrap()), false, cx);
        })
    });
    let selected = f.label(cx, "line-selection");
    assert_eq!(selected.as_deref(), Some("1 line selected"));
    assert_eq!(f.label(cx, "take-lines").as_deref(), Some("Revert lines"));
    f.click(cx, "take-lines");
    assert_eq!(f.file(), text("FIVE", "THIRTY").replace("THIRTY\n", ""));
    assert_eq!(f.label(cx, "line-selection"), None);
    f.click(cx, ("notification-show", 0usize));
    // Now the diff of what is not staged.
    let button = f.label(cx, ("take-hunk", 0usize));
    assert_eq!(button.as_deref(), Some("Stage hunk"));
}

#[gpui_kit::test]
fn lines_changed_since_are_left_alone(cx: &mut TestAppContext) {
    let last = text("five, again", "thirty");
    let f = open(cx, &last);
    f.click(cx, ("take-hunk", 0usize));
    f.click(cx, ("take-hunk", 1usize));
    assert_eq!((f.file(), f.status()), (last, String::new()));
    let titles = [0usize, 1].map(|i| f.label(cx, ("notification-title", i)).unwrap());
    assert_eq!(
        titles,
        ["These lines have changed since", "Already reverted"]
    );
    assert_eq!(f.label(cx, ("notification-undo", 0usize)), None);
    f.click(cx, ("notification-show", 0usize));
    let shown = cx.update(|cx| f.view.read(cx).diff_path().map(str::to_owned));
    assert_eq!(shown, None);
}

#[gpui_kit::test]
fn a_commit_out_of_the_branch_has_nothing_to_revert(cx: &mut TestAppContext) {
    let f = open(cx, &text("FIVE", "THIRTY"));
    git(f.dir.path(), &["switch", "-q", "-c", "old", "HEAD~2"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.reload(cx)));
    cx.run_until_parked();
    f.open_second(cx);
    assert!(cx.update(|cx| f.view.read(cx).diff_document().is_some()));
    assert_eq!(f.label(cx, ("take-hunk", 0usize)), None);
}
