mod common;

use std::sync::Arc;

use common::{git, open_repo};
use fluxio_app::ui::actions::bind_keys;
use fluxio_app::ui::repo_view::RepoView;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext};

struct Fixture {
    _dir: tempfile::TempDir,
    handle: AnyWindowHandle,
    view: Entity<RepoView>,
}

/// Two files of 60 lines, changed at 10 and at 40; "Needle" is on 9, 10 and 11, "far" on 25 alone.
fn open(cx: &mut TestAppContext) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let text = |changed: bool| -> String {
        let line = |i: usize| match i {
            9 => "a needle here\n".to_owned(),
            10 if changed => "Needle and needle\n".to_owned(),
            11 => "É needle\n".to_owned(),
            25 => "far away\n".to_owned(),
            40 if changed => "changed\n".to_owned(),
            _ => format!("line {i}\n"),
        };
        (1..=60).map(line).collect()
    };
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let write = |changed| {
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.path().join(name), text(changed)).unwrap();
        }
    };
    write(false);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "First"]);
    write(true);
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let settings = dir.path().join(".git/settings");
    let (handle, view) = open_repo(cx, reader, dir.path(), &settings);
    cx.update(bind_keys);
    common::resize(cx, handle, 1200., 900.);
    let fixture = Fixture {
        _dir: dir,
        handle,
        view,
    };
    fixture.click(cx, "working-row");
    fixture.click(cx, ("unstaged-file", 0usize));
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

    fn press(&self, cx: &mut TestAppContext, keys: &[&str]) {
        let main = match cx.update(|cx| cx.platform_info().is_mac()) {
            true => "cmd",
            false => "ctrl",
        };
        for keys in keys {
            cx.update_window(self.handle, |_, window, cx| {
                window.render_frame(cx);
                window.press(&keys.replace("main", main), cx);
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
        }
    }

    fn write(&self, cx: &mut TestAppContext, text: &str) {
        for letter in text.chars() {
            self.press(cx, &[&letter.to_string()]);
        }
    }

    fn label(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) -> Option<String> {
        let id = id.into();
        cx.update_window(self.handle, |_, window, cx| {
            window.render_frame(cx);
            let found = window.try_find(id)?;
            Some(found.label().unwrap_or_default().to_owned())
        })
        .unwrap()
    }

    fn count(&self, cx: &mut TestAppContext) -> String {
        self.label(cx, "file-search-count").unwrap()
    }
}

#[gpui_kit::test]
fn every_place_is_counted_and_the_steps_go_round(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.press(cx, &["main-f"]);
    assert_eq!(fixture.count(cx), "");
    fixture.write(cx, "needle");
    // The lines that did not change count too, and a line can have the text twice.
    assert_eq!(fixture.count(cx), "1/4");
    fixture.press(cx, &["enter", "down"]);
    assert_eq!(fixture.count(cx), "3/4");
    fixture.press(cx, &["enter", "enter"]);
    assert_eq!(fixture.count(cx), "1/4");
    fixture.press(cx, &["shift-enter"]);
    assert_eq!(fixture.count(cx), "4/4");
    fixture.press(cx, &["up", "main-shift-g", "main-g"]);
    assert_eq!(fixture.count(cx), "3/4");
    fixture.click(cx, "file-search-case");
    assert_eq!(fixture.count(cx).split('/').nth(1), Some("3"));
    // The same line on both sides counts once.
    fixture.click(cx, "diff-layout-split");
    assert_eq!(fixture.count(cx).split('/').nth(1), Some("3"));
}

#[gpui_kit::test]
fn the_bar_stays_for_the_next_file_and_closes_before_it(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.click(cx, "file-search-open");
    fixture.write(cx, "é");
    assert_eq!(fixture.count(cx), "1/1");
    fixture.click(cx, ("unstaged-file", 1usize));
    let path = |cx: &mut TestAppContext| {
        let path = |view: &RepoView| view.diff_path().map(str::to_owned);
        fixture.view.read_with(cx, |view, _| path(view))
    };
    assert_eq!(path(cx).as_deref(), Some("b.txt"));
    assert_eq!(fixture.count(cx), "1/1");
    fixture.press(cx, &["escape"]);
    assert_eq!(fixture.label(cx, "file-search"), None);
    assert_eq!(path(cx).as_deref(), Some("b.txt"));
    fixture.press(cx, &["escape"]);
    assert_eq!(path(cx), None);
    // The graph keeps its own search, and the bar does not come back.
    fixture.press(cx, &["main-f"]);
    assert!(fixture.label(cx, "search-bar").is_some());
    fixture.click(cx, ("unstaged-file", 0usize));
    assert_eq!(fixture.label(cx, "file-search"), None);
}

#[gpui_kit::test]
fn a_text_in_the_hidden_lines_is_a_click_away(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.press(cx, &["main-f"]);
    fixture.write(cx, "far");
    assert_eq!(fixture.count(cx), "0 results");
    fixture.click(cx, "file-search-whole");
    assert_eq!(fixture.count(cx), "1/1");
    assert_eq!(fixture.label(cx, "file-search-whole"), None);
    let whole = fixture.view.read_with(cx, |view, _| view.diff_whole_file());
    assert!(!whole, "for this time only");
}

#[gpui_kit::test]
fn the_blame_is_searched_too(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.press(cx, &["main-f"]);
    fixture.write(cx, "far");
    fixture.click(cx, "diff-blame");
    assert_eq!(fixture.count(cx), "1/1");
    fixture.press(cx, &["main-f"]);
    fixture.write(cx, "line 5");
    assert_eq!(fixture.count(cx).split('/').nth(1), Some("11"));
    fixture.press(cx, &["escape", "escape"]);
    assert!(fixture.label(cx, ("diff-hunk", 0usize)).is_some());
    assert_eq!(fixture.label(cx, "file-search"), None);
}

#[gpui_kit::test]
fn the_selected_text_is_searched(cx: &mut TestAppContext) {
    let fixture = open(cx);
    fixture.press(cx, &["main-a", "main-f"]);
    assert_eq!(
        fixture.count(cx),
        "",
        "several lines are not a text to find"
    );
}
