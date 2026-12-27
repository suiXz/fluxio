mod common;

use std::path::PathBuf;

use common::{git, open_demo, with_git};
use fluxio_app::model::conflict_list::RowState;
use fluxio_app::model::merge_result::{BlockState, Side};
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// A file as it was, then as each side has it; nothing where a side deletes it.
type Versions = (
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
);

const SIMPLE: Versions = (
    "a.txt",
    "let a = one(two);\n",
    Some("let b = one(two);\n"),
    Some("let a = one(three);\n"),
);
const PLAIN: Versions = ("b.txt", "x\n", Some("mine\n"), Some("theirs\n"));
const GONE: Versions = ("c.txt", "x\n", Some("mine\n"), None);

/// `main` and `theirs` change the same files, and the merge, or the rebase, stops.
fn open(cx: &mut TestAppContext, files: &[Versions], operation: &str) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Test"]);
    git(&demo, &["config", "user.email", "test@example.test"]);
    let commit = |message: &str, content: fn(&Versions) -> Option<&'static str>| {
        for file in files {
            match content(file) {
                Some(text) => std::fs::write(demo.join(file.0), text).unwrap(),
                None => std::fs::remove_file(demo.join(file.0)).unwrap(),
            }
        }
        git(&demo, &["add", "--all"]);
        git(&demo, &["commit", "-q", "-m", message]);
    };
    commit("Base", |file| Some(file.1));
    git(&demo, &["switch", "-q", "-c", "theirs"]);
    commit("Theirs", |file| file.3);
    git(&demo, &["switch", "-q", "main"]);
    commit("Mine", |file| file.2);
    std::process::Command::new("git")
        .current_dir(&demo)
        .args([operation, "theirs"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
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
        cx.update(|cx| self.view.update(cx, |view, cx| view.reload(cx)));
        self.settle(cx);
    }

    fn settle(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.label(cx, "toolbar");
        cx.run_until_parked();
    }

    fn click_with(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, keys: Modifiers) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.change_modifiers(keys, cx);
            window.click(id, cx);
            window.change_modifiers(Modifiers::default(), cx);
        })
        .unwrap();
        self.settle(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.click_with(cx, id, Modifiers::default());
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        self.settle(cx);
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

    fn row(&self, cx: &mut TestAppContext, index: usize) -> String {
        self.label(cx, ("conflict-row", index)).unwrap()
    }

    fn states(&self, cx: &mut TestAppContext) -> Vec<RowState> {
        let rows = cx.read(|cx| self.view.read(cx).conflict_rows());
        rows.into_iter().map(|row| row.state).collect()
    }

    fn on_disk(&self, file: &str) -> Option<String> {
        std::fs::read_to_string(self.demo.join(file)).ok()
    }

    fn unmerged(&self) -> String {
        git(&self.demo, &["diff", "--name-only", "--diff-filter=U"])
    }

    /// The id of the last message.
    fn notification(&self, cx: &mut TestAppContext, title: &str) -> usize {
        let found = (0..20).rev().find(|id| {
            let label = self.label(cx, ("notification-title", *id));
            label.is_some_and(|label| label == title)
        });
        found.unwrap_or_else(|| panic!("no message {title}"))
    }
}

#[gpui_kit::test]
fn several_files_open_the_list_with_what_each_side_did(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN, GONE], "merge");
    f.click(cx, "operation-resolve");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    let title = f.label(cx, "conflict-list-title").unwrap();
    assert_eq!(title, "Merge of theirs into main — 3 files to resolve");
    assert_eq!(f.row(cx, 0), "a.txt — 1 simple conflict");
    assert_eq!(f.row(cx, 1), "b.txt — 1 conflict");
    assert_eq!(
        f.row(cx, 2),
        "c.txt — Deleted on one side, modified on the other"
    );
    assert_eq!(
        f.label(cx, ("conflicts-take-right", 2usize)).unwrap(),
        "Delete c.txt, like theirs"
    );
}

#[gpui_kit::test]
fn one_file_opens_the_editor_at_once(cx: &mut TestAppContext) {
    let f = open(cx, &[PLAIN], "merge");
    f.click(cx, "operation-resolve");
    assert_eq!(f.label(cx, "conflict-list"), None);
    assert!(f.label(cx, "conflict-editor").is_some());
}

#[gpui_kit::test]
fn a_side_is_taken_for_a_whole_file_then_given_back(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN, GONE], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflicts-take-right", 1usize));
    assert_eq!(f.on_disk("b.txt").as_deref(), Some("theirs\n"));
    assert_eq!(f.row(cx, 1), "b.txt — Version from theirs kept");
    f.click(cx, ("conflicts-take-right", 2usize));
    assert_eq!(f.on_disk("c.txt"), None);
    assert_eq!(f.states(cx)[2], RowState::Deleted);
    assert_eq!(f.unmerged(), "a.txt");
    f.click(cx, ("conflicts-unresolve", 2usize));
    f.click(cx, ("conflicts-unresolve", 1usize));
    assert_eq!(f.unmerged(), "a.txt\nb.txt\nc.txt");
    assert_eq!(f.on_disk("c.txt").as_deref(), Some("mine\n"));
    assert_eq!(f.states(cx)[2], RowState::Whole);
}

#[gpui_kit::test]
fn a_rebase_takes_the_side_with_the_name_shown(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "rebase");
    f.click(cx, "operation-resolve");
    assert_eq!(
        f.label(cx, "conflicts-left").as_deref(),
        Some("main · Mine")
    );
    f.click(cx, ("conflicts-take-left", 1usize));
    assert_eq!(f.on_disk("b.txt").as_deref(), Some("mine\n"));
    assert_eq!(f.states(cx)[1], RowState::Taken(Side::Left));
}

#[gpui_kit::test]
fn chosen_files_take_a_side_together(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN, GONE], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-row", 0usize));
    assert_eq!(f.label(cx, "conflicts-chosen"), None);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    f.click_with(cx, ("conflict-row", 2usize), shift);
    let command = cx.read(Modifiers::secondary_key);
    f.click_with(cx, ("conflict-row", 1usize), command);
    assert_eq!(
        f.label(cx, "conflicts-chosen").as_deref(),
        Some("2 files selected")
    );
    f.click(cx, "conflicts-take-chosen-right");
    assert_eq!(f.unmerged(), "b.txt");
    assert_eq!(f.on_disk("a.txt").as_deref(), SIMPLE.3);
    assert_eq!(f.on_disk("c.txt"), None);
    let id = f.notification(cx, "2 files resolved");
    f.click(cx, ("notification-unresolve", id));
    assert_eq!(f.unmerged(), "a.txt\nb.txt\nc.txt");
}

#[gpui_kit::test]
fn the_wand_only_prepares_the_files(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "merge");
    f.click(cx, "operation-resolve");
    let before = f.on_disk("a.txt");
    f.click(cx, "conflicts-prepare-simple");
    assert_eq!(f.row(cx, 0), "a.txt — Simple conflicts resolved, to review");
    assert_eq!(
        (f.on_disk("a.txt"), f.unmerged().as_str()),
        (before, "a.txt\nb.txt")
    );
    f.click(cx, ("conflicts-open", 0usize));
    let blocks = cx.read(|cx| f.view.read(cx).conflict_blocks());
    assert_eq!(blocks, [BlockState::Merged]);
    // Nothing was chosen by hand: leaving asks nothing.
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-editor"), None);
    assert!(f.label(cx, "conflict-list").is_some());
    f.click(cx, ("conflicts-open", 0usize));
    f.click(cx, "conflict-save");
    assert_eq!(f.on_disk("a.txt").as_deref(), Some("let b = one(three);\n"));
}

#[gpui_kit::test]
fn a_saved_result_asks_before_going_away(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, "conflicts-prepare-simple");
    f.click(cx, ("conflicts-open", 0usize));
    f.click(cx, "conflict-save");
    f.click(cx, "conflict-all-files");
    assert_eq!(f.states(cx)[0], RowState::Own);
    f.click(cx, ("conflicts-unresolve", 0usize));
    assert_eq!(f.unmerged(), "b.txt");
    f.notification(cx, "Your result for a.txt will be lost");
    f.click(cx, ("conflicts-unresolve", 0usize));
    assert_eq!(f.unmerged(), "a.txt\nb.txt");
}

#[gpui_kit::test]
fn the_last_file_saved_can_go_back_from_its_message(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, "conflict-merge-simple");
    f.click(cx, "conflict-save");
    assert_eq!(f.unmerged(), "");
    let id = f.notification(cx, "a.txt is resolved");
    f.click(cx, ("notification-unresolve", id));
    f.click(cx, ("notification-unresolve", id));
    assert_eq!(f.unmerged(), "a.txt");
}

#[gpui_kit::test]
fn taking_a_side_asks_when_the_file_was_edited_elsewhere(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "merge");
    std::fs::write(f.demo.join("b.txt"), "by hand\n").unwrap();
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflicts-take-left", 1usize));
    assert_eq!(f.on_disk("b.txt").as_deref(), Some("by hand\n"));
    f.click(cx, ("conflicts-take-left", 1usize));
    assert_eq!(f.on_disk("b.txt").as_deref(), Some("mine\n"));
}

#[gpui_kit::test]
fn the_list_stays_until_the_merge_is_over(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflicts-take-left", 0usize));
    f.click(cx, ("conflicts-take-left", 1usize));
    let title = f.label(cx, "conflict-list-title").unwrap();
    assert!(title.ends_with("everything is resolved"), "{title}");
    git(&f.demo, &["commit", "-q", "-m", "Merged"]);
    f.reload(cx);
    assert_eq!(f.label(cx, "conflict-list"), None);
}

#[gpui_kit::test]
fn escape_forgets_the_chosen_files_then_closes_the_list(cx: &mut TestAppContext) {
    let f = open(cx, &[SIMPLE, PLAIN], "merge");
    f.click(cx, "operation-resolve");
    f.click(cx, ("conflict-row", 0usize));
    f.press(cx, "escape");
    assert!(f.label(cx, "conflict-list").is_some());
    f.press(cx, "escape");
    assert_eq!(f.label(cx, "conflict-list"), None);
}
