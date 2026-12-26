mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::{git, open_demo, with_git};
use fluxio_app::settings::set_edits_files;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    demo: PathBuf,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

const FILE: &str = "notes.txt";

/// "notes.txt" is committed with two lines, then its second line changes.
fn open(cx: &mut TestAppContext) -> Fixture {
    let (dir, demo, handle, view) = open_demo(cx);
    cx.update(with_git);
    git(&demo, &["config", "user.name", "Dana"]);
    git(&demo, &["config", "user.email", "dana@example.test"]);
    std::fs::write(demo.join(FILE), "one\ntwo\n").unwrap();
    std::fs::write(demo.join("other.txt"), "a\n").unwrap();
    git(&demo, &["add", "."]);
    git(&demo, &["commit", "-q", "-m", "Notes"]);
    std::fs::write(demo.join(FILE), "one\n2\n").unwrap();
    std::fs::write(demo.join("other.txt"), "b\n").unwrap();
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
        self.view.update(cx, |view, cx| view.reload(cx));
        self.settle(cx);
    }

    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update_window(self.handle, |_, window, cx| window.render_frame(cx))
                .unwrap();
        }
        cx.run_until_parked();
    }

    fn edit(&self, cx: &mut TestAppContext, path: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            self.view
                .update(cx, |view, cx| view.edit_file(path, window, cx))
        })
        .unwrap();
        self.settle(cx);
    }

    fn typed(&self, cx: &mut TestAppContext, text: &str) {
        cx.update_window(self.handle, |_, window, cx| window.input(text, cx))
            .unwrap();
        self.settle(cx);
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        cx.update_window(self.handle, |_, window, cx| window.press(keys, cx))
            .unwrap();
        self.settle(cx);
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        self.settle(cx);
    }

    fn shows(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> bool {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    fn text(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, cx| view.edited_text(cx))
    }

    fn unsaved(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.edit_unsaved())
    }

    fn on_disk(&self) -> String {
        std::fs::read_to_string(self.demo.join(FILE)).unwrap()
    }

    fn write(&self, text: &str) {
        std::fs::write(self.demo.join(FILE), text).unwrap();
    }

    fn branch(&self) -> String {
        let head = std::fs::read_to_string(self.demo.join(".git/HEAD")).unwrap();
        head.trim()
            .trim_start_matches("ref: refs/heads/")
            .to_owned()
    }
}

/// The row of a file in the list: "notes.txt", then "other.txt".
fn row(path: &str) -> ElementId {
    ("unstaged-file", usize::from(path != FILE)).into()
}

#[gpui_kit::test]
fn a_file_opens_as_a_diff_then_is_edited_and_saved(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |view, cx| view.select_working(cx));
    fixture.settle(cx);
    fixture.click(cx, row(FILE));
    assert!(fixture.shows(cx, "diff-view"));
    assert!(!fixture.shows(cx, "file-editor"));
    fixture.click(cx, "file-edit");
    assert!(fixture.shows(cx, "file-editor"));
    assert_eq!(fixture.text(cx).unwrap(), "one\n2\n");
    assert!(!fixture.shows(cx, "edit-unsaved"));
    fixture.typed(cx, "é");
    assert!(fixture.shows(cx, "edit-unsaved"));
    // Nothing is saved alone.
    assert_eq!(fixture.on_disk(), "one\n2\n");
    fixture.press(cx, "secondary-s");
    assert_eq!(fixture.on_disk(), "éone\n2\n");
    assert!(!fixture.shows(cx, "edit-unsaved"));
}

#[gpui_kit::test]
fn the_text_stays_behind_the_diff(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    fixture.click(cx, "file-diff");
    assert!(fixture.shows(cx, "diff-view"));
    assert!(fixture.shows(cx, "edit-unsaved"));
    fixture.click(cx, "file-edit");
    assert_eq!(fixture.text(cx).unwrap(), "xone\n2\n");
    assert!(fixture.unsaved(cx));
}

#[gpui_kit::test]
fn a_save_is_said_and_the_user_goes_on_writing(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    assert!(!fixture.shows(cx, "edit-saved"));
    fixture.typed(cx, "x");
    assert!(!fixture.shows(cx, "edit-saved"));
    fixture.click(cx, "edit-save");
    assert_eq!(fixture.on_disk(), "xone\n2\n");
    assert!(fixture.shows(cx, "edit-saved"));
    // The keyboard is still in the text.
    fixture.typed(cx, "y");
    assert_eq!(fixture.text(cx).unwrap(), "xyone\n2\n");
    assert!(!fixture.shows(cx, "edit-saved"));
}

#[gpui_kit::test]
fn the_diff_says_that_it_leaves_out_what_is_not_saved(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.click(cx, "file-diff");
    assert!(!fixture.shows(cx, "edit-left-out"));
    fixture.click(cx, "file-edit");
    fixture.typed(cx, "x");
    fixture.click(cx, "file-diff");
    assert!(fixture.shows(cx, "edit-left-out"));
    fixture.click(cx, "edit-save");
    assert_eq!(fixture.on_disk(), "xone\n2\n");
    assert!(!fixture.shows(cx, "edit-left-out"));
    let shows_it = fixture.view.read_with(cx, |view, _| {
        let hunks = &view.diff_document().unwrap().diff.hunks;
        let mut lines = hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.any(|line| line.content == "xone")
    });
    assert!(shows_it);
}

#[gpui_kit::test]
fn undoing_what_was_typed_leaves_nothing_to_save(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    assert!(fixture.unsaved(cx));
    fixture.press(cx, "secondary-z");
    assert_eq!(fixture.text(cx).unwrap(), "one\n2\n");
    assert!(!fixture.unsaved(cx));
}

#[gpui_kit::test]
fn a_file_without_changes_is_edited_too(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["checkout", "-q", FILE]);
    fixture.reload(cx);
    fixture.edit(cx, FILE);
    assert!(fixture.shows(cx, "file-editor"));
    assert!(!fixture.shows(cx, "file-diff"));
    fixture.typed(cx, "x");
    fixture.press(cx, "secondary-s");
    // It has a diff now.
    assert!(fixture.shows(cx, "file-diff"));
    fixture.click(cx, "file-diff");
    assert!(fixture.shows(cx, "diff-view"));
}

#[gpui_kit::test]
fn the_editor_stays_when_the_last_change_goes(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.write("one\ntwo\n");
    fixture.reload(cx);
    assert!(fixture.shows(cx, "file-editor"));
    assert_eq!(fixture.text(cx).unwrap(), "one\ntwo\n");
}

#[gpui_kit::test]
fn closing_asks_before_losing_a_text(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    fixture.click(cx, "edit-close");
    assert!(fixture.shows(cx, "prompt"));
    fixture.click(cx, "prompt-cancel");
    assert_eq!(fixture.text(cx).unwrap(), "xone\n2\n");
    fixture.click(cx, "edit-close");
    fixture.click(cx, "prompt-other");
    assert!(!fixture.shows(cx, "file-editor"));
    assert_eq!(fixture.on_disk(), "one\n2\n");
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    fixture.click(cx, "edit-close");
    fixture.click(cx, "prompt-confirm");
    assert!(!fixture.shows(cx, "file-editor"));
    assert_eq!(fixture.on_disk(), "xone\n2\n");
}

#[gpui_kit::test]
fn another_file_opens_once_the_question_is_answered(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |view, cx| view.select_working(cx));
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    fixture.click(cx, row("other.txt"));
    assert!(fixture.shows(cx, "file-editor"));
    fixture.click(cx, "prompt-confirm");
    assert_eq!(fixture.on_disk(), "xone\n2\n");
    assert!(fixture.shows(cx, "diff-view"));
    let path = fixture
        .view
        .read_with(cx, |view, _| view.diff_path().map(str::to_owned));
    assert_eq!(path.as_deref(), Some("other.txt"));
}

#[gpui_kit::test]
fn a_checkout_waits_for_the_answer(cx: &mut TestAppContext) {
    let fixture = open(cx);
    git(&fixture.demo, &["branch", "side"]);
    fixture.reload(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    let checkout = |cx: &mut TestAppContext| {
        let action = fluxio_git::actions::GitAction::Switch {
            branch: "side".into(),
        };
        fixture
            .view
            .update(cx, |view, cx| view.run_action(action, cx));
        fixture.settle(cx);
    };
    checkout(cx);
    assert!(fixture.shows(cx, "prompt"));
    assert_eq!(fixture.branch(), "main");
    fixture.click(cx, "prompt-other");
    assert_eq!(fixture.branch(), "side");
    assert_eq!(fixture.on_disk(), "one\n2\n");
}

#[gpui_kit::test]
fn a_file_changed_elsewhere_is_followed_until_something_is_typed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.write("elsewhere\n");
    fixture.reload(cx);
    assert_eq!(fixture.text(cx).unwrap(), "elsewhere\n");
    assert!(!fixture.shows(cx, "edit-elsewhere"));
    fixture.typed(cx, "x");
    fixture.write("again\n");
    fixture.reload(cx);
    assert!(fixture.shows(cx, "edit-elsewhere"));
    assert_eq!(fixture.text(cx).unwrap(), "xelsewhere\n");
    // Saving never writes over it without a choice.
    fixture.press(cx, "secondary-s");
    assert_eq!(fixture.on_disk(), "again\n");
    fixture.click(cx, "edit-compare");
    assert!(fixture.shows(cx, "diff-view"));
    let lines = fixture.view.read_with(cx, |view, _| {
        let hunks = &view.diff_document().unwrap().diff.hunks;
        hunks[0]
            .lines
            .iter()
            .map(|l| l.content.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(lines, ["again", "xelsewhere"]);
    fixture.click(cx, "edit-keep");
    assert!(fixture.shows(cx, "file-editor"));
    assert!(!fixture.shows(cx, "edit-elsewhere"));
    fixture.press(cx, "secondary-s");
    assert_eq!(fixture.on_disk(), "xelsewhere\n");
}

#[gpui_kit::test]
fn a_change_is_seen_at_the_save_even_when_nothing_told_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    fixture.write("elsewhere\n");
    fixture.press(cx, "secondary-s");
    assert_eq!(fixture.on_disk(), "elsewhere\n");
    assert!(fixture.shows(cx, "edit-elsewhere"));
    fixture.click(cx, "edit-take");
    assert_eq!(fixture.text(cx).unwrap(), "elsewhere\n");
    assert!(!fixture.unsaved(cx));
}

#[gpui_kit::test]
fn a_file_deleted_elsewhere_can_be_kept(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    fixture.typed(cx, "x");
    std::fs::remove_file(fixture.demo.join(FILE)).unwrap();
    fixture.reload(cx);
    assert!(fixture.shows(cx, "edit-elsewhere"));
    assert!(!fixture.shows(cx, "edit-compare"));
    fixture.click(cx, "edit-keep");
    fixture.press(cx, "secondary-s");
    assert_eq!(fixture.on_disk(), "xone\n2\n");
}

#[gpui_kit::test]
fn what_is_not_text_says_so(cx: &mut TestAppContext) {
    let fixture = open(cx);
    std::fs::write(fixture.demo.join(FILE), b"caf\xe9\n").unwrap();
    fixture.reload(cx);
    fixture.edit(cx, FILE);
    assert!(fixture.shows(cx, "edit-refused"));
    assert!(!fixture.shows(cx, "edit-save"));
    fixture.click(cx, "edit-close");
    assert!(!fixture.shows(cx, "file-editor"));
}

#[gpui_kit::test]
fn the_setting_takes_the_editor_away(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.view.update(cx, |view, cx| view.select_working(cx));
    fixture.settle(cx);
    cx.update(|cx| set_edits_files(false, cx));
    fixture.click(cx, row(FILE));
    assert!(!fixture.shows(cx, "file-edit"));
    fixture.edit(cx, FILE);
    assert!(!fixture.shows(cx, "file-editor"));
}

#[gpui_kit::test]
fn the_margin_marks_follow_what_is_typed(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.edit(cx, FILE);
    let marks = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        let marks = fixture.view.read_with(cx, |view, cx| view.edit_marks(cx));
        marks.iter().map(|m| (m.start, m.end)).collect::<Vec<_>>()
    };
    assert_eq!(marks(cx), vec![(4, 5)]);
    fixture.typed(cx, "x\n");
    assert_eq!(marks(cx), vec![(0, 1), (6, 7)]);
}
