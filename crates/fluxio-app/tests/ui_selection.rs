//! Several commits selected in the graph.

mod common;

use std::path::PathBuf;

use common::{git, open_demo};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, TestAppContext,
};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

const COMMAND: Modifiers = Modifiers {
    platform: true,
    control: false,
    alt: false,
    shift: false,
    function: false,
};
const SHIFT: Modifiers = Modifiers {
    platform: false,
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
        assert_eq!(comparison.base, commits[5].id);
        assert_eq!(comparison.target, commits[2].id);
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
