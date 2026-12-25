mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{git, open_repo};
use fluxio_app::settings::DiffLayout;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::{ClickOptions, TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext, ElementId, Entity, MouseButton, Pixels, Point, TestAppContext,
    point, px,
};

struct Fixture {
    _dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

const BEFORE: &str = "start\n  old one\n  old two\nend\n";
const AFTER: &str = "start\n  new one\n\n  new two\nend\n";

fn write(repo: &Path, text: &str) {
    std::fs::write(repo.join("file.txt"), text).unwrap();
}

/// A repository whose file went from `before` to `after`, committed or not.
fn open(cx: &mut TestAppContext, before: &str, after: &str, committed: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    write(&repo, before);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "before"]);
    write(&repo, after);
    if committed {
        git(&repo, &["commit", "-q", "-a", "-m", "after"]);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(&repo).unwrap());
    let (handle, view) = open_repo(cx, reader, &repo, &dir.path().join("settings"));
    let fixture = Fixture {
        _dir: dir,
        handle,
        view,
    };
    if committed {
        cx.update(|cx| fixture.view.update(cx, |view, cx| view.select_row(0, cx)));
        cx.run_until_parked();
        fixture.click(cx, ("detail-file", 0usize));
    } else {
        fixture.click(cx, "working-row");
        fixture.click(cx, ("unstaged-file", 0usize));
    }
    fixture
}

impl Fixture {
    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.click_with(cx, id, ClickOptions::new());
    }

    fn click_with(&self, cx: &mut TestAppContext, id: impl Into<ElementId>, options: ClickOptions) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.click_with_options(id, options, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// Drags from the left edge of an element to the right edge of another.
    fn drag(&self, cx: &mut TestAppContext, from: impl Into<ElementId>, to: impl Into<ElementId>) {
        let (from, to) = (self.edges(cx, from).0, self.edges(cx, to).1);
        cx.update_window(self.handle, |_, window, cx| window.drag(from, to, cx))
            .unwrap();
        cx.run_until_parked();
    }

    fn edges(
        &self,
        cx: &mut TestAppContext,
        id: impl Into<ElementId>,
    ) -> (Point<Pixels>, Point<Pixels>) {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let bounds = window.find(id).bounds();
            let y = bounds.center().y;
            (
                point(bounds.left() + px(30.), y),
                point(bounds.right() - px(30.), y),
            )
        })
        .unwrap()
    }

    fn press(&self, cx: &mut TestAppContext, key: &str) {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn copy(&self, cx: &mut TestAppContext) -> Option<String> {
        self.press(cx, "secondary-c");
        copied(cx)
    }

    fn shown(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }
}

fn copied(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

#[gpui_kit::test]
fn dragged_lines_are_copied_without_numbers_or_signs(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    fixture.drag(cx, ("diff-line", 4usize), ("diff-line", 6usize));
    assert_eq!(fixture.copy(cx).as_deref(), Some("  new one\n\n  new two"));
}

#[gpui_kit::test]
fn a_selection_stays_on_its_side(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    cx.update(|cx| {
        fixture
            .view
            .update(cx, |view, cx| view.set_diff_layout(DiffLayout::Split, cx))
    });
    fixture.drag(cx, ("diff-old", 1usize), ("diff-new", 4usize));
    assert_eq!(
        fixture.copy(cx).as_deref(),
        Some("start\n  old one\n  old two")
    );
    fixture.drag(cx, ("diff-new", 2usize), ("diff-new", 4usize));
    assert_eq!(fixture.copy(cx).as_deref(), Some("  new one\n\n  new two"));
}

#[gpui_kit::test]
fn a_double_click_selects_a_word(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    // After the two numbers and the sign.
    let on_text = point(px(106.), px(10.));
    let twice = ClickOptions::new().with_offset(on_text).with_count(2);
    fixture.click_with(cx, ("diff-line", 1usize), twice);
    assert_eq!(fixture.copy(cx).as_deref(), Some("start"));
}

#[gpui_kit::test]
fn everything_is_selected_with_the_keyboard(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    fixture.press(cx, "secondary-a");
    assert_eq!(
        fixture.copy(cx).as_deref(),
        Some("start\n  old one\n  old two\n  new one\n\n  new two\nend")
    );
}

#[gpui_kit::test]
fn escape_drops_the_selection_then_closes(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    fixture.drag(cx, ("diff-line", 1usize), ("diff-line", 2usize));
    fixture.press(cx, "escape");
    assert!(fixture.shown(cx, "diff-view"));
    assert_eq!(cx.read(|cx| fixture.view.read(cx).selected_code()), None);
    fixture.press(cx, "escape");
    assert!(!fixture.shown(cx, "diff-view"));
}

#[gpui_kit::test]
fn a_drag_does_not_choose_a_line_to_stage(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, false);
    let chosen = |cx: &mut TestAppContext, line| {
        cx.read(|cx| fixture.view.read(cx).is_line_selected((0, line)))
    };
    // Row 2 is the first line taken out: line 1 of the hunk.
    fixture.drag(cx, ("diff-line", 2usize), ("diff-line", 2usize));
    assert_eq!(fixture.copy(cx).as_deref(), Some("  old one"));
    assert!(!chosen(cx, 1));
    fixture.click(cx, ("diff-line", 2usize));
    assert!(chosen(cx, 1));
    assert_eq!(cx.read(|cx| fixture.view.read(cx).selected_code()), None);
}

#[gpui_kit::test]
fn a_double_click_leaves_the_lines_to_stage_as_they_were(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, false);
    let on_text = ClickOptions::new().with_offset(point(px(125.), px(10.)));
    // Both clicks are sent.
    fixture.click_with(cx, ("diff-line", 2usize), on_text.with_count(2));
    assert!(!cx.read(|cx| fixture.view.read(cx).is_line_selected((0, 1))));
    assert_eq!(fixture.copy(cx).as_deref(), Some("old"));
}

#[gpui_kit::test]
fn lines_chosen_to_be_staged_are_copied_too(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, false);
    fixture.click(cx, ("diff-line", 6usize));
    fixture.click(cx, ("diff-line", 4usize));
    assert_eq!(fixture.copy(cx).as_deref(), Some("  new one\n  new two"));
}

#[gpui_kit::test]
fn the_blame_is_copied_without_its_margin(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    fixture.click(cx, "diff-blame");
    // The left edge of a line is its commit: the drag starts after it.
    let start = fixture.edges(cx, ("blame-line", 0usize)).0 + point(px(290.), px(0.));
    let end = fixture.edges(cx, ("blame-line", 1usize)).1;
    cx.update_window(fixture.handle, |_, window, cx| window.drag(start, end, cx))
        .unwrap();
    assert_eq!(fixture.copy(cx).as_deref(), Some("start\n  new one"));
    fixture.press(cx, "escape");
    assert!(fixture.shown(cx, "blame-view"));
}

#[gpui_kit::test]
fn the_right_click_copies(cx: &mut TestAppContext) {
    let fixture = open(cx, BEFORE, AFTER, true);
    fixture.drag(cx, ("diff-line", 1usize), ("diff-line", 1usize));
    cx.update_window(fixture.handle, |_, window, cx| {
        window.right_click(("diff-line", 2usize), cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(fixture.handle, |_, window, cx| {
        window.render_frame(cx);
        let entry = window.find_by_label("Copy").bounds().center();
        window.pointer_move(entry, None, cx);
        window.pointer_down(entry, MouseButton::Left, cx);
        window.pointer_up(entry, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(copied(cx).as_deref(), Some("start"));
}

#[gpui_kit::test]
fn holding_the_pointer_below_the_list_scrolls_it(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|i| format!("line {i}\n")).collect();
    let fixture = open(cx, "", &long, true);
    let from = fixture.edges(cx, ("diff-line", 1usize)).0;
    let step = |cx: &mut TestAppContext,
                act: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        cx.update_window(fixture.handle, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let below = point(from.x + px(500.), px(5000.));
    step(cx, &|window, cx| {
        window.pointer_down(from, MouseButton::Left, cx);
        window.pointer_move(below, Some(MouseButton::Left), cx);
    });
    let lines = |cx: &mut TestAppContext| {
        cx.read(|cx| fixture.view.read(cx).selected_code())
            .map_or(0, |text| text.lines().count())
    };
    let first = lines(cx);
    for _ in 0..100 {
        cx.executor().advance_clock(Duration::from_millis(30));
        step(cx, &|_, _| ());
    }
    assert!(first < 60, "{first} lines were on screen");
    assert_eq!(lines(cx), 200);
    step(cx, &|window, cx| {
        window.pointer_up(below, MouseButton::Left, cx)
    });
    // Released: moving the pointer changes nothing.
    step(cx, &|window, cx| window.pointer_move(from, None, cx));
    assert_eq!(lines(cx), 200);
}
