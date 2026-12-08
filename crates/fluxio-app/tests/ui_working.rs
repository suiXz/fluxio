mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{git, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::LineKind;
use fluxio_git::{GixRepository, RepoChange};
use futures::channel::mpsc::{self, UnboundedSender};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, ScrollDelta, TestAppContext, point, px};

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
    changes: UnboundedSender<RepoChange>,
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

/// Opens a repository of `commits` commits (c0 is the oldest), after `prepare` changed its files.
fn open(cx: &mut TestAppContext, commits: usize, prepare: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    for i in 0..commits {
        write(&repo, "a.txt", &format!("{i}\n"));
        write(&repo, "b.txt", "1\n2\n3\n");
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", &format!("c{i}")]);
    }
    prepare(&repo);
    let reader = Arc::new(GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    let (changes, feed) = mpsc::unbounded();
    cx.update(|cx| view.update(cx, |view, cx| view.watch_changes(feed, None, cx)));
    Fixture {
        _dir: dir,
        repo,
        handle,
        view,
        changes,
    }
}

impl Fixture {
    /// Reports a change and waits until it is read.
    fn changed(&self, cx: &mut TestAppContext, change: RepoChange) {
        cx.executor().advance_clock(Duration::from_secs(60));
        self.changes.unbounded_send(change).unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(key, cx))
            .unwrap();
        cx.run_until_parked();
    }

    /// Accessible name of an element on screen, if it is there.
    fn label(&self, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let element = window.try_find(id)?;
            Some(element.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn on_working(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| self.view.read(cx).on_working())
    }

    fn selected(&self, cx: &mut TestAppContext) -> Option<usize> {
        cx.update(|cx| self.view.read(cx).selected_row())
    }

    /// Changed lines of the open diff, with their sign.
    fn diff(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let view = self.view.read(cx);
            let hunks = view.diff_document().map(|doc| &doc.diff.hunks);
            let lines = hunks.into_iter().flatten().flat_map(|h| &h.lines);
            lines
                .filter_map(|line| match line.kind {
                    LineKind::Added => Some(format!("+{}", line.content)),
                    LineKind::Removed => Some(format!("-{}", line.content)),
                    LineKind::Context => None,
                })
                .collect()
        })
    }
}

#[gpui_kit::test]
fn a_clean_repository_has_no_working_row(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |_| {});
    assert_eq!(fixture.label(cx, "working-row"), None);
    assert!(fixture.label(cx, ("commit-row", 0usize)).is_some());
}

#[gpui_kit::test]
fn changes_are_listed_above_the_commits_in_two_groups(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| {
        write(repo, "a.txt", "staged\n");
        git(repo, &["add", "a.txt"]);
        write(repo, "a.txt", "on disk\n");
        write(repo, "new/c.txt", "1\n");
    });
    assert_eq!(
        fixture.label(cx, "working-row").as_deref(),
        Some("Uncommitted changes, 2 files")
    );
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let working = window.find("working-row").bounds();
        let first = window.find(("commit-row", 0usize)).bounds();
        assert_eq!(working.bottom(), first.top());
    })
    .unwrap();
    assert_eq!(
        fixture.selected(cx),
        Some(0),
        "HEAD stays selected at first"
    );

    fixture.click(cx, "working-row");
    assert!(fixture.on_working(cx));
    assert_eq!(fixture.selected(cx), None);
    assert_eq!(
        fixture.label(cx, "unstaged-header").as_deref(),
        Some("Unstaged, 2")
    );
    assert_eq!(
        fixture.label(cx, "staged-header").as_deref(),
        Some("Staged, 1")
    );
    let file = |cx: &mut _, id: &'static str, i: usize| fixture.label(cx, (id, i));
    assert_eq!(file(cx, "unstaged-file", 0).as_deref(), Some("a.txt"));
    assert_eq!(file(cx, "unstaged-file", 1).as_deref(), Some("new/c.txt"));
    assert_eq!(file(cx, "staged-file", 0).as_deref(), Some("a.txt"));
    assert_eq!(fixture.label(cx, "detail-message"), None);
}

#[gpui_kit::test]
fn a_file_opens_the_diff_of_its_group(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| {
        write(repo, "a.txt", "staged\n");
        git(repo, &["add", "a.txt"]);
        write(repo, "a.txt", "on disk\n");
    });
    fixture.click(cx, "working-row");
    fixture.click(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.diff(cx), ["-staged", "+on disk"]);
    fixture.press(cx, "escape");
    assert!(fixture.on_working(cx));
    fixture.click(cx, ("staged-file", 0usize));
    assert_eq!(fixture.diff(cx), ["-1", "+staged"]);
}

#[gpui_kit::test]
fn arrows_go_through_the_working_row(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| write(repo, "a.txt", "x\n"));
    fixture.press(cx, "up");
    assert!(fixture.on_working(cx));
    fixture.press(cx, "up");
    assert!(fixture.on_working(cx));
    fixture.press(cx, "down");
    assert!(!fixture.on_working(cx));
    assert_eq!(fixture.selected(cx), Some(0));
    assert!(fixture.label(cx, "detail-message").is_some());
}

#[gpui_kit::test]
fn saving_files_updates_the_row_and_the_open_diff(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |_| {});
    write(&fixture.repo, "a.txt", "x\n");
    fixture.changed(cx, RepoChange::Files);
    assert_eq!(
        fixture.label(cx, "working-row").as_deref(),
        Some("Uncommitted changes, 1 file")
    );
    fixture.click(cx, "working-row");
    fixture.click(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.diff(cx), ["-1", "+x"]);
    // Same number of lines: the list does not change, the diff does.
    write(&fixture.repo, "a.txt", "y\n");
    fixture.changed(cx, RepoChange::Files);
    assert_eq!(fixture.diff(cx), ["-1", "+y"]);
}

#[gpui_kit::test]
fn committing_everything_goes_back_to_the_new_commit(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| write(repo, "a.txt", "x\n"));
    fixture.click(cx, "working-row");
    fixture.click(cx, ("unstaged-file", 0usize));
    git(&fixture.repo, &["commit", "-q", "-am", "done"]);
    fixture.changed(cx, RepoChange::History);
    assert_eq!(fixture.label(cx, "working-row"), None);
    assert!(!fixture.on_working(cx));
    assert_eq!(fixture.selected(cx), Some(0));
    assert_eq!(fixture.label(cx, "diff-view"), None);
    assert_eq!(
        fixture.label(cx, ("commit-row", 0usize)).as_deref(),
        Some("done")
    );
}

#[gpui_kit::test]
fn a_new_commit_keeps_the_working_row_selected(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| write(repo, "a.txt", "x\n"));
    fixture.click(cx, "working-row");
    git(
        &fixture.repo,
        &["commit", "-q", "--allow-empty", "-m", "other"],
    );
    fixture.changed(cx, RepoChange::History);
    assert!(fixture.on_working(cx));
    assert!(fixture.label(cx, ("unstaged-file", 0usize)).is_some());
}

#[gpui_kit::test]
fn the_commits_on_screen_do_not_move_when_the_row_appears(cx: &mut TestAppContext) {
    let fixture = open(cx, 80, |_| {});
    let top_of = |cx: &mut TestAppContext| {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            window.find(("commit-row", 50usize)).bounds().top()
        })
        .unwrap()
    };
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let delta = ScrollDelta::Pixels(point(px(0.), px(-1200.)));
        window.scroll("commit-list", delta, cx);
    })
    .unwrap();
    let before = top_of(cx);
    write(&fixture.repo, "a.txt", "x\n");
    fixture.changed(cx, RepoChange::Files);
    assert!(cx.update(|cx| fixture.view.read(cx).snapshot().unwrap().has_working()));
    assert_eq!(top_of(cx), before);
    git(&fixture.repo, &["checkout", "-q", "a.txt"]);
    fixture.changed(cx, RepoChange::Files);
    assert_eq!(top_of(cx), before);
}

#[gpui_kit::test]
fn the_first_files_of_a_new_repository_are_shown(cx: &mut TestAppContext) {
    let fixture = open(cx, 0, |repo| write(repo, "a.txt", "x\n"));
    assert_eq!(fixture.label(cx, "empty-repo"), None);
    fixture.click(cx, "working-row");
    fixture.click(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.diff(cx), ["+x"]);
}

#[gpui_kit::test]
fn history_of_a_renamed_file_is_read_under_its_committed_name(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| {
        git(repo, &["mv", "b.txt", "renamed.txt"]);
        write(repo, "new.txt", "1\n");
    });
    fixture.click(cx, "working-row");
    fixture.click(cx, ("staged-file", 0usize));
    fixture.click(cx, "diff-history");
    assert_eq!(fixture.label(cx, "history-path").as_deref(), Some("b.txt"));
    assert!(fixture.label(cx, ("history-commit", 0usize)).is_some());
    fixture.press(cx, "escape");
    fixture.press(cx, "escape");
    // A file that was never committed has neither history nor blame.
    fixture.click(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.diff(cx), ["+1"]);
    assert_eq!(fixture.label(cx, "diff-history"), None);
    assert_eq!(fixture.label(cx, "diff-blame"), None);
}

#[gpui_kit::test]
fn a_conflict_is_named(cx: &mut TestAppContext) {
    let fixture = open(cx, 1, |repo| {
        for (branch, content) in [("other", "theirs\n"), ("mine", "ours\n")] {
            git(repo, &["switch", "-q", "-c", branch, "main"]);
            write(repo, "a.txt", content);
            git(repo, &["commit", "-q", "-am", branch]);
        }
        let merge = std::process::Command::new("git")
            .current_dir(repo)
            .args(["-c", "user.name=T", "-c", "user.email=t@example.test"])
            .args(["merge", "-q", "other"])
            .output()
            .unwrap();
        assert!(!merge.status.success());
    });
    fixture.click(cx, "working-row");
    assert_eq!(
        fixture.label(cx, ("unstaged-file", 0usize)).as_deref(),
        Some("a.txt, conflict")
    );
}

#[gpui_kit::test]
fn hiding_a_branch_keeps_the_working_row(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| {
        git(repo, &["branch", "old", "HEAD~1"]);
        write(repo, "a.txt", "x\n");
    });
    fixture.click(cx, "working-row");
    cx.update(|cx| {
        let view = fixture.view.clone();
        view.update(cx, |view, cx| view.hide_ref("old", cx));
    });
    cx.run_until_parked();
    assert!(fixture.on_working(cx));
    assert!(fixture.label(cx, "working-row").is_some());
}

#[gpui_kit::test]
fn each_group_has_its_frame_even_when_it_is_empty(cx: &mut TestAppContext) {
    let fixture = open(cx, 2, |repo| {
        for i in 0..80 {
            write(repo, &format!("folder/{i:02}.txt"), "x\n");
        }
    });
    fixture.click(cx, "working-row");
    assert_eq!(
        fixture.label(cx, "staged-header").as_deref(),
        Some("Staged, 0")
    );
    assert_eq!(fixture.label(cx, "unstage-all"), None, "nothing to unstage");
    assert!(fixture.label(cx, "stage-all").is_some());
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let [unstaged, staged, form] =
            ["unstaged-scroll", "staged-scroll", "commit-form"].map(|id| window.find(id).bounds());
        // Both share the height, above the form; the long list scrolls inside its frame.
        assert!((unstaged.size.height - staged.size.height).abs() <= px(1.));
        assert!(unstaged.bottom() < staged.top() && staged.bottom() < form.top());
        assert!(window.try_find(("unstaged-file", 79usize)).is_none());
        let down = ScrollDelta::Pixels(point(px(0.), px(-5000.)));
        window.scroll("unstaged-scroll", down, cx);
        window.render_frame(cx);
        assert!(window.try_find(("unstaged-file", 79usize)).is_some());
    })
    .unwrap();
}
