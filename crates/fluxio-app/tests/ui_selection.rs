//! Several commits selected in the graph.

mod common;

use std::path::PathBuf;

use common::{SYSTEMS, as_if_on, git, open_demo, with_git};
use fluxio_app::ui::commands::CommandId;
use fluxio_app::ui::repo_view::RepoView;
use fluxio_core::RebaseAction;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, OperatingSystem,
    TestAppContext,
};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// ⌘ on a Mac, Ctrl elsewhere.
const COMMAND: Modifiers = Modifiers {
    platform: cfg!(target_os = "macos"),
    control: !cfg!(target_os = "macos"),
    alt: false,
    shift: false,
    function: false,
};
const SHIFT: Modifiers = Modifiers {
    platform: false,
    control: false,
    shift: true,
    ..COMMAND
};

fn open(cx: &mut TestAppContext) -> Fixture {
    let (_dir, demo, handle, view) = open_demo(cx);
    Fixture {
        _dir,
        demo,
        handle,
        view,
    }
}

impl Fixture {
    fn reload(&self, cx: &mut TestAppContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        cx.run_until_parked();
    }

    fn summary(&self, cx: &mut TestAppContext, row: usize) -> String {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            snapshot.commits[row].summary.clone()
        })
    }

    fn chosen(&self, cx: &mut TestAppContext) -> Vec<usize> {
        cx.update(|cx| self.view.read(cx).chosen_rows())
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, keys: Modifiers) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.change_modifiers(keys, cx);
            window.click(id, cx);
            window.change_modifiers(Modifiers::default(), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click_row(&self, cx: &mut TestAppContext, row: usize, keys: Modifiers) {
        self.click(cx, ("commit-row", row), keys);
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn right_click(&self, cx: &mut TestAppContext, row: usize) {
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
}

fn copied(cx: &mut TestAppContext) -> String {
    cx.update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text())
        .unwrap_or_default()
}

#[gpui_kit::test]
fn command_click_adds_and_takes_out_commits(cx: &mut TestAppContext) {
    let f = open(cx);
    // Row 1 is a stash.
    f.click_row(cx, 2, Modifiers::default());
    f.click_row(cx, 4, COMMAND);
    f.click_row(cx, 3, COMMAND);
    assert_eq!(f.chosen(cx), [2, 3, 4]);
    let title = f.label(cx, "selection-title");
    assert_eq!(title.as_deref(), Some("3 commits selected"));
    let second = f.summary(cx, 3);
    assert_eq!(f.label(cx, ("selected-commit", 1usize)), Some(second));
    f.click_row(cx, 4, COMMAND);
    assert_eq!(f.chosen(cx), [2, 3]);
    // The cross of the panel does the same; the last one shows its details again.
    f.click(cx, ("selection-remove", 1usize), Modifiers::default());
    assert_eq!(f.chosen(cx), [2]);
    assert_eq!(f.label(cx, "selection-title"), None);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let summary = f.summary(cx, 2);
    let message = f.label(cx, "detail-message").unwrap_or_default();
    assert!(message.starts_with(&summary), "{message}");
}

#[gpui_kit::test]
fn the_key_that_adds_commits_is_the_one_of_the_system(cx: &mut TestAppContext) {
    for os in SYSTEMS {
        as_if_on(cx, os);
        let f = open(cx);
        let command = cx.update(|cx| Modifiers::secondary_key(cx));
        let other = match os {
            OperatingSystem::Mac => Modifiers::control(),
            _ => Modifiers::super_key(),
        };
        f.click_row(cx, 2, Modifiers::default());
        f.click_row(cx, 4, command);
        assert_eq!(f.chosen(cx), [2, 4], "{os:?}");
        f.click_row(cx, 5, other);
        assert_eq!(f.chosen(cx), [5], "{os:?}");
    }
}

#[gpui_kit::test]
fn a_plain_click_leaves_one_commit(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 2, Modifiers::default());
    f.click_row(cx, 4, COMMAND);
    f.click_row(cx, 4, Modifiers::default());
    assert_eq!(f.chosen(cx), [4]);
}

#[gpui_kit::test]
fn shift_click_goes_on_to_the_commit(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 2, Modifiers::default());
    let parent = cx.update(|cx| {
        let snapshot = f.view.read(cx).snapshot().unwrap();
        let parent = &snapshot.commits[2].parents[0];
        snapshot.row_of(parent).unwrap()
    });
    f.click_row(cx, parent, SHIFT);
    assert_eq!(f.chosen(cx), [2, parent]);
}

#[gpui_kit::test]
fn shift_and_the_arrows_take_more_or_less_and_escape_ends(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 5, Modifiers::default());
    f.press(cx, "shift-down");
    f.press(cx, "shift-down");
    assert_eq!(f.chosen(cx), [5, 6, 7]);
    f.press(cx, "shift-up");
    assert_eq!(f.chosen(cx), [5, 6]);
    f.press(cx, "escape");
    assert_eq!(f.chosen(cx), [6]);
    f.press(cx, "shift-up");
    assert_eq!(f.chosen(cx), [5, 6]);
    f.press(cx, "down");
    assert_eq!(f.chosen(cx), [6]);
}

#[gpui_kit::test]
fn a_right_click_keeps_the_selection_it_is_made_in(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 5, Modifiers::default());
    f.press(cx, "shift-down");
    f.press(cx, "shift-down");
    f.right_click(cx, 6);
    assert_eq!(f.chosen(cx), [5, 6, 7]);
    assert!(!f.has_entry(cx, "Copy SHA"));
    assert!(!f.has_entry(cx, "Compare These 2 Commits"));
    let summaries = [5, 6, 7].map(|row| f.summary(cx, row)).join("\n");
    f.choose(cx, "Copy the 3 Summaries");
    assert_eq!(copied(cx), summaries);
    f.right_click(cx, 5);
    f.choose(cx, "Copy the 3 SHAs");
    let shas = copied(cx);
    assert!(shas.lines().all(|sha| sha.len() == 40), "{shas}");
    assert_eq!(shas.lines().count(), 3);
    f.right_click(cx, 2);
    assert_eq!(f.chosen(cx), [2]);
    assert!(f.has_entry(cx, "Copy SHA"));
}

#[gpui_kit::test]
fn two_commits_are_compared_from_the_oldest(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 5, Modifiers::default());
    f.click_row(cx, 2, COMMAND);
    f.right_click(cx, 5);
    f.choose(cx, "Compare These 2 Commits");
    cx.update(|cx| {
        let view = f.view.read(cx);
        let commits = &view.snapshot().unwrap().commits;
        let comparison = view.comparison().unwrap();
        assert_eq!(comparison.base.as_ref(), Some(&commits[5].id));
        assert_eq!(comparison.target.as_ref(), Some(&commits[2].id));
    });
    f.press(cx, "escape");
    assert_eq!(f.chosen(cx), [2, 5], "the selection comes back");
}

#[gpui_kit::test]
fn the_selection_holds_when_the_graph_moves(cx: &mut TestAppContext) {
    let f = open(cx);
    f.click_row(cx, 5, Modifiers::default());
    f.click_row(cx, 7, COMMAND);
    let before = [5, 7].map(|row| f.summary(cx, row));
    git(
        &f.demo,
        &["commit", "-q", "--allow-empty", "-m", "One more"],
    );
    f.reload(cx);
    let rows = f.chosen(cx);
    let after: Vec<String> = rows.iter().map(|row| f.summary(cx, *row)).collect();
    assert_eq!(after, before);
    assert_ne!(rows, [5, 7], "the rows moved");
}

#[gpui_kit::test]
fn a_hidden_commit_leaves_the_selection(cx: &mut TestAppContext) {
    let f = open(cx);
    let row = |cx: &mut TestAppContext, summary: &str| {
        cx.update(|cx| {
            let snapshot = f.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary).unwrap()
        })
    };
    let (head, fix) = (row(cx, "Local work not pushed"), row(cx, "Fix date format"));
    let export = row(cx, "Add CSV export");
    f.click_row(cx, head, Modifiers::default());
    f.click_row(cx, fix, COMMAND);
    // The current one is hidden: another selected commit takes its place.
    f.click_row(cx, export, COMMAND);
    cx.update(|cx| f.view.update(cx, |view, cx| view.show_only_ref("main", cx)));
    cx.run_until_parked();
    let rows = f.chosen(cx);
    let left: Vec<String> = rows.iter().map(|row| f.summary(cx, *row)).collect();
    assert_eq!(left, ["Local work not pushed", "Fix date format"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.show_all_refs(cx)));
    cx.run_until_parked();
    assert_eq!(f.chosen(cx).len(), 2);
}

/// `side` has One, Two and Three, by date before the last commit of `main`.
fn open_side(cx: &mut TestAppContext) -> Fixture {
    let f = open(cx);
    cx.update(with_git);
    git(&f.demo, &["config", "user.name", "Test"]);
    git(&f.demo, &["config", "user.email", "test@example.test"]);
    git(&f.demo, &["stash", "-q", "--include-untracked"]);
    git(&f.demo, &["switch", "-q", "-c", "side"]);
    for (file, message) in [("1.txt", "One"), ("2.txt", "Two"), ("3.txt", "Three")] {
        std::fs::write(f.demo.join(file), "new\n").unwrap();
        git(&f.demo, &["add", file]);
        git(&f.demo, &["commit", "-q", "-m", message]);
    }
    git(&f.demo, &["switch", "-q", "main"]);
    f.reload(cx);
    f
}

impl Fixture {
    fn row(&self, cx: &mut TestAppContext, summary: &str) -> usize {
        cx.update(|cx| {
            let snapshot = self.view.read(cx).snapshot().unwrap();
            let mut commits = snapshot.commits.iter();
            commits.position(|c| c.summary == summary).unwrap()
        })
    }

    /// Clicks the first commit, then adds the others.
    fn take(&self, cx: &mut TestAppContext, summaries: &[&str]) {
        for (i, summary) in summaries.iter().enumerate() {
            let row = self.row(cx, summary);
            let keys = if i == 0 {
                Modifiers::default()
            } else {
                COMMAND
            };
            self.click_row(cx, row, keys);
        }
    }

    fn log(&self, count: usize) -> Vec<String> {
        let count = format!("-{count}");
        let log = git(&self.demo, &["log", &count, "--format=%s"]);
        log.lines().map(str::to_owned).collect()
    }

    fn undo(&self, cx: &mut TestAppContext) {
        cx.update(|cx| self.view.update(cx, |view, cx| view.undo_last(cx)));
        cx.run_until_parked();
        self.reload(cx);
    }
}

#[gpui_kit::test]
fn the_oldest_commit_is_copied_first_whatever_the_clicks(cx: &mut TestAppContext) {
    let f = open_side(cx);
    f.take(cx, &["Three", "One", "Two"]);
    let row = f.row(cx, "Two");
    f.right_click(cx, row);
    f.choose(cx, "Cherry-pick 3 Commits onto main");
    f.reload(cx);
    assert_eq!(f.log(4), ["Three", "Two", "One", "Local work not pushed"]);
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("3 commits copied"));
    let text = f.label(cx, ("notification-text", 0usize));
    assert_eq!(text.as_deref(), Some("On main"));
    f.undo(cx);
    assert_eq!(f.log(1), ["Local work not pushed"]);
}

#[gpui_kit::test]
fn the_newest_commit_is_reverted_first(cx: &mut TestAppContext) {
    let f = open_side(cx);
    git(&f.demo, &["switch", "-q", "side"]);
    f.reload(cx);
    f.take(cx, &["One", "Three"]);
    f.click(cx, ("selection-action", 1usize), Modifiers::default());
    f.reload(cx);
    assert_eq!(f.log(2), ["Revert \"One\"", "Revert \"Three\""]);
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("2 commits reverted"));
}

#[gpui_kit::test]
fn an_action_that_cannot_run_says_why(cx: &mut TestAppContext) {
    let f = open_side(cx);
    let reason = |cx: &mut TestAppContext, i: usize| f.label(cx, ("selection-reason", i));
    f.take(cx, &["One", "Two", "Fix date format"]);
    assert_eq!(
        reason(cx, 0).as_deref(),
        Some("1 commit is already in main")
    );
    assert_eq!(reason(cx, 1).as_deref(), Some("2 commits are not in main"));
    f.click(cx, ("selection-action", 0usize), Modifiers::default());
    assert_eq!(f.log(1), ["Local work not pushed"]);
    let row = f.row(cx, "One");
    f.right_click(cx, row);
    let greyed = "Cherry-pick 3 Commits onto main — 1 commit is already in main";
    assert!(f.has_entry(cx, greyed));
    f.press(cx, "escape");
    f.take(cx, &["One", "Merge topics a, b and c"]);
    assert_eq!(reason(cx, 0).as_deref(), Some("a merge is selected"));
    assert_eq!(reason(cx, 1).as_deref(), Some("a merge is selected"));
}

#[gpui_kit::test]
fn the_palette_acts_on_all_the_selected_commits(cx: &mut TestAppContext) {
    let f = open_side(cx);
    f.take(cx, &["One", "Two"]);
    let commands = cx.update(|cx| f.view.read(cx).commands());
    let find = |label: &str| commands.iter().find(|c| c.label == label);
    let pick = find("Cherry-pick 2 Commits onto main").unwrap();
    assert_eq!(pick.reason, None);
    assert!(pick.other_name.contains('2'), "{}", pick.other_name);
    let squash = find("Squash into One…").unwrap();
    assert_eq!(squash.reason.as_deref(), Some("2 commits are not in main"));
    assert!(find("Revert This Commit").is_none());
    let CommandId::Repo(id) = pick.id.clone() else {
        panic!("not a command of the repository");
    };
    cx.update_window(f.handle, |_, window, cx| {
        f.view
            .update(cx, |view, cx| view.run_command(&id, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(f.log(2), ["Two", "One"]);
}

#[gpui_kit::test]
fn staged_files_stop_the_series(cx: &mut TestAppContext) {
    let f = open_side(cx);
    std::fs::write(f.demo.join("staged.txt"), "staged\n").unwrap();
    git(&f.demo, &["add", "staged.txt"]);
    f.reload(cx);
    f.label(cx, "toolbar");
    cx.run_until_parked();
    f.take(cx, &["One", "Two"]);
    f.click(cx, ("selection-action", 0usize), Modifiers::default());
    let title = f.label(cx, ("notification-title", 0usize));
    assert_eq!(title.as_deref(), Some("The cherry-pick failed"));
    assert!(f.label(cx, ("notification-stash", 0usize)).is_some());
    assert_eq!(f.log(1), ["Local work not pushed"]);
}

/// On `side`, with One and Three selected.
fn on_side(cx: &mut TestAppContext) -> Fixture {
    let f = open_side(cx);
    git(&f.demo, &["switch", "-q", "side"]);
    f.reload(cx);
    f.take(cx, &["One", "Three"]);
    f
}

fn plan_of(f: &Fixture, cx: &mut TestAppContext) -> Vec<(String, RebaseAction)> {
    cx.update(|cx| {
        let plan = f.view.read(cx).rebase_plan().expect("plan open");
        let steps = plan.steps.iter();
        steps.map(|s| (s.summary.clone(), s.action)).collect()
    })
}

fn steps(expected: &[(&str, RebaseAction)]) -> Vec<(String, RebaseAction)> {
    let expected = expected.iter();
    expected.map(|(name, a)| (name.to_string(), *a)).collect()
}

#[gpui_kit::test]
fn a_squash_opens_the_plan_with_the_commits_joined(cx: &mut TestAppContext) {
    use RebaseAction::{Pick, Squash};
    let f = on_side(cx);
    f.click(cx, ("selection-action", 2usize), Modifiers::default());
    let expected = steps(&[("Two", Pick), ("Three", Squash), ("One", Pick)]);
    assert_eq!(plan_of(&f, cx), expected);
    let moved = f.label(cx, ("plan-moved", 1usize));
    assert_eq!(moved.as_deref(), Some("Moved down 1 row"));
    assert_eq!(f.label(cx, ("plan-moved", 0usize)), None);
    // Nothing runs before the button of the plan.
    assert_eq!(f.log(3), ["Three", "Two", "One"]);
    f.click(cx, "plan-start", Modifiers::default());
    f.reload(cx);
    assert_eq!(f.log(3), ["Two", "One", "Local work not pushed"]);
    let message = git(&f.demo, &["log", "-1", "--format=%B", "HEAD~1"]);
    assert_eq!(message.trim(), "One\n\nThree");
}

#[gpui_kit::test]
fn a_fixup_and_a_drop_open_the_plan_already_set(cx: &mut TestAppContext) {
    use RebaseAction::{Drop, Fixup, Pick};
    let f = on_side(cx);
    let row = f.row(cx, "One");
    f.right_click(cx, row);
    f.choose(cx, "Fixup into the Oldest…");
    let expected = steps(&[("Two", Pick), ("Three", Fixup), ("One", Pick)]);
    assert_eq!(plan_of(&f, cx), expected);
    f.press(cx, "escape");

    f.take(cx, &["One", "Three"]);
    let row = f.row(cx, "One");
    f.right_click(cx, row);
    f.choose(cx, "Drop These 2 Commits…");
    let expected = steps(&[("Three", Drop), ("Two", Pick), ("One", Drop)]);
    assert_eq!(plan_of(&f, cx), expected);
}

#[gpui_kit::test]
fn a_squash_that_cannot_run_says_why(cx: &mut TestAppContext) {
    let f = open_side(cx);
    let reason = |cx: &mut TestAppContext| f.label(cx, ("selection-reason", 2usize));
    f.take(cx, &["One", "Local work not pushed"]);
    assert_eq!(reason(cx).as_deref(), Some("1 commit is not in main"));
    f.take(cx, &["Local work not pushed", "Fix date format"]);
    assert_eq!(
        reason(cx).as_deref(),
        Some("A merge is in the range: it cannot be kept yet.")
    );
    // Too far down to be clicked.
    let oldest = f.row(cx, "Initial commit");
    f.take(cx, &["Local work not pushed"]);
    cx.update(|cx| f.view.update(cx, |view, cx| view.toggle_row(oldest, cx)));
    assert_eq!(
        reason(cx).as_deref(),
        Some("nothing comes before the oldest")
    );
}
