mod common;

use std::path::{Path, PathBuf};

use common::{git, open_demo, with_git};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

fn open(cx: &mut TestAppContext, prepare: impl FnOnce(&Path)) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    prepare(&demo);
    let fixture = Fixture {
        _dir: dir,
        demo,
        handle,
        view,
    };
    fixture.reload(cx);
    fixture
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn row_of(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary).unwrap()
        })
    }

    /// Right-clicks the commit.
    fn open_menu(&self, cx: &mut TestAppContext, summary: &str) {
        let row = self.row_of(cx, summary);
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(("commit-row", row), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn has_entry(&self, cx: &mut TestAppContext, label: &str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    }

    fn choose(&self, cx: &mut TestAppContext, label: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let centre = window.find_by_label(label).bounds().center();
            window.pointer_move(centre, None, cx);
            window.pointer_down(centre, MouseButton::Left, cx);
            window.pointer_up(centre, MouseButton::Left, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
        self.reload(cx);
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

    /// Undoes from the Repository menu.
    fn undo(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.undo_last(cx)));
        cx.run_until_parked();
        self.reload(cx);
    }

    fn last(&self) -> String {
        git(&self.demo, &["log", "-1", "--format=%s"])
    }
}

#[gpui_kit::test]
fn a_commit_of_another_branch_is_cherry_picked(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add CSV export");
    fixture.choose(cx, "Cherry-pick onto main");
    assert_eq!(fixture.last(), "Add CSV export");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Commit copied"));
}

#[gpui_kit::test]
fn a_commit_already_in_the_branch_is_greyed(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Fix date format");
    assert!(fixture.has_entry(cx, "Cherry-pick onto main — already in main"));
    assert!(!fixture.has_entry(cx, "Cherry-pick onto main"));
}

#[gpui_kit::test]
fn the_reasons_stay_inside_the_menu(cx: &mut TestAppContext) {
    let f = open(cx, |_| {});
    f.open_menu(cx, "Report polish");
    cx.update_window(f.handle, |_, window, cx| {
        window.render_frame(cx);
        let menu = window.find("popup-menu").bounds();
        let reasons = window.find_all("pick-reason");
        assert!(reasons.len() > 2, "{reasons:?}");
        for reason in reasons {
            let (label, bounds) = (reason.label(), reason.bounds());
            assert!(
                bounds.right() <= menu.right(),
                "{label:?} {bounds:?} {menu:?}"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn staged_files_stop_the_cherry_pick(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        std::fs::write(demo.join("staged.txt"), "staged\n").unwrap();
        git(demo, &["add", "staged.txt"]);
    });
    fixture.open_menu(cx, "Add CSV export");
    fixture.choose(cx, "Cherry-pick onto main");
    assert_eq!(fixture.last(), "Local work not pushed");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The cherry-pick failed"));
    assert!(fixture.label(cx, ("notification-stash", 0usize)).is_some());
}

#[gpui_kit::test]
fn a_merge_commit_asks_whose_changes_to_copy(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["switch", "-q", "feature/login"]);
        git(
            demo,
            &[
                "merge",
                "-q",
                "--no-ff",
                "-m",
                "Merge export",
                "feature/export",
            ],
        );
        git(demo, &["switch", "-q", "main"]);
    });
    fixture.open_menu(cx, "Merge export");
    fixture.choose(cx, "Cherry-pick onto main");
    let title = fixture.label(cx, "prompt-title").unwrap_or_default();
    assert!(title.starts_with("Cherry-pick the merge "), "{title}");
    assert_eq!(
        fixture.label(cx, "prompt-confirm").as_deref(),
        Some("Changes from feature/export")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.last(), "Merge export");
    assert!(fixture.demo.join("src/export.php").exists());
}

#[gpui_kit::test]
fn the_other_button_copies_the_changes_of_the_merged_into_side(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        for side in ["left", "right"] {
            git(demo, &["switch", "-q", "-c", side, "main"]);
            std::fs::write(demo.join(format!("{side}.txt")), side).unwrap();
            git(demo, &["add", "."]);
            git(demo, &["commit", "-q", "-m", &format!("Add {side}")]);
        }
        git(demo, &["switch", "-q", "left"]);
        git(
            demo,
            &["merge", "-q", "--no-ff", "-m", "Merge right", "right"],
        );
        git(demo, &["switch", "-q", "main"]);
    });
    fixture.open_menu(cx, "Merge right");
    fixture.choose(cx, "Cherry-pick onto main");
    // `left` moved to the merge: its first parent has no name left.
    let first = git(&fixture.demo, &["rev-parse", "--short", "left~1"]);
    let other = fixture.label(cx, "prompt-other");
    assert_eq!(other, Some(format!("Changes from {first}")));
    fixture.click(cx, "prompt-other");
    assert_eq!(fixture.last(), "Merge right");
    assert!(fixture.demo.join("left.txt").exists());
    assert!(!fixture.demo.join("right.txt").exists());
}

#[gpui_kit::test]
fn a_commit_of_the_branch_is_reverted(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add CSV export");
    assert!(fixture.has_entry(cx, "Revert This Commit — not in main"));
    // The menu is long: closed first, so that it does not cover the next row.
    cx.update_window(fixture.handle, |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    fixture.open_menu(cx, "Fix date format");
    fixture.choose(cx, "Revert This Commit");
    assert_eq!(fixture.last(), "Revert \"Fix date format\"");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("Commit reverted"));
}

#[gpui_kit::test]
fn reverting_a_merge_names_the_branch_it_takes_away(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(
            demo,
            &[
                "merge",
                "-q",
                "--no-ff",
                "-m",
                "Merge export",
                "feature/export",
            ],
        );
    });
    fixture.open_menu(cx, "Merge export");
    fixture.choose(cx, "Revert This Commit");
    let title = fixture.label(cx, "prompt-title");
    assert_eq!(
        title.as_deref(),
        Some("Revert the merge of feature/export?")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.last(), "Revert \"Merge export\"");
    assert!(!fixture.demo.join("src/export.php").exists());
}

impl Fixture {
    fn right_click(&self, cx: &mut TestAppContext, target: impl Into<ElementId>) {
        let target = target.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.right_click(target, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_branch_is_merged_with_a_commit_when_it_diverged(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add logo");
    fixture.choose(cx, "Merge feature/export into main…");
    assert_eq!(
        fixture.label(cx, "prompt-title").as_deref(),
        Some("Merge feature/export into main")
    );
    assert_eq!(
        fixture.label(cx, "merge-count").as_deref(),
        Some("2 commits come in.")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.last(), "Merge branch 'feature/export'");
    let parents = git(&fixture.demo, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split(' ').count(), 2);
}

#[gpui_kit::test]
fn fast_forward_only_offers_a_merge_commit(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["branch", "export", "feature/export"]);
    });
    fixture.right_click(cx, "ref:export");
    fixture.choose(cx, "Merge export into main…");
    fixture.click(cx, ("merge-mode", 2usize));
    assert_eq!(
        fixture.label(cx, ("merge-mode", 2usize)).as_deref(),
        Some("◉ Fast-forward only")
    );
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.last(), "Local work not pushed");
    let title = fixture.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The merge failed"));
    fixture.click(cx, ("notification-merge-commit", 0usize));
    assert_eq!(fixture.last(), "Merge branch 'export'");
}

#[gpui_kit::test]
fn a_branch_already_merged_is_greyed(cx: &mut TestAppContext) {
    let fixture = open(cx, |demo| {
        git(demo, &["branch", "old", "main~2"]);
    });
    fixture.right_click(cx, "ref:old");
    assert!(fixture.has_entry(cx, "Merge old into main… — already in main"));
}

#[gpui_kit::test]
fn a_cherry_pick_is_undone_from_its_message(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add CSV export");
    fixture.choose(cx, "Cherry-pick onto main");
    assert!(fixture.label(cx, ("notification-undo", 0usize)).is_some());
    fixture.click(cx, ("notification-undo", 0usize));
    assert_eq!(fixture.last(), "Local work not pushed");
    let title = fixture.label(cx, ("notification-title", 1usize));
    assert_eq!(title.as_deref(), Some("Cherry-pick undone"));
}

#[gpui_kit::test]
fn nothing_is_undone_once_the_branch_moved(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add CSV export");
    fixture.choose(cx, "Cherry-pick onto main");
    git(
        &fixture.demo,
        &["commit", "--allow-empty", "-m", "Later work"],
    );
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.last(), "Later work");
    let title = fixture.label(cx, ("notification-title", 1usize));
    assert_eq!(title.as_deref(), Some("Nothing to undo"));
}

#[gpui_kit::test]
fn a_pushed_cherry_pick_is_undone_by_a_revert(cx: &mut TestAppContext) {
    let fixture = open(cx, |_| {});
    fixture.open_menu(cx, "Add CSV export");
    fixture.choose(cx, "Cherry-pick onto main");
    git(
        &fixture.demo,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    fixture.reload(cx);
    fixture.undo(cx);
    assert_eq!(fixture.last(), "Revert \"Add CSV export\"");
}
