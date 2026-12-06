mod common;

use std::sync::Arc;

use common::{make_demo, open_repo};
use fluxio_app::settings::{Column, Settings};
use fluxio_app::ui::actions::ToggleDateColumn;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext, px};

fn open(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<fluxio_app::ui::repo_view::RepoView>,
) {
    let demo = dir.join("fixture/demo");
    if !demo.exists() {
        make_demo(dir);
    }
    let reader = Arc::new(fluxio_git::GixRepository::open(&demo).unwrap());
    open_repo(cx, reader, &demo, &dir.join("settings"))
}

#[gpui_kit::test]
fn header_names_the_three_default_columns(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _view) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("header-refs").label(), Some("BRANCHE / TAG"));
        assert_eq!(window.find("header-graph").label(), Some("GRAPHE"));
        assert_eq!(
            window.find("header-message").label(),
            Some("MESSAGE DU COMMIT")
        );
        for hidden in ["header-author", "header-date", "header-sha"] {
            assert!(window.try_find(hidden).is_none(), "{hidden} is shown");
        }
        assert!(window.try_find(("commit-author", 0usize)).is_none());
        let header = window.find("header-message").bounds().left();
        let cell = window.find(("commit-message", 0usize)).bounds().left();
        assert!((header - cell).abs() <= px(0.5), "{header:?} != {cell:?}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn optional_columns_show_and_are_remembered(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, view) = open(cx, dir.path());
    cx.update(|cx| view.update(cx, |view, cx| view.toggle_column(Column::Author, cx)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(ToggleDateColumn), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("header-author").label(), Some("AUTEUR"));
        assert_eq!(window.find("header-date").label(), Some("DATE"));
        assert!(window.try_find("header-sha").is_none());
        assert!(window.find(("commit-author", 0usize)).visible());
        assert!(window.find(("commit-date", 0usize)).visible());
        let header = window.find("header-date").bounds().left();
        let cell = window.find(("commit-date", 0usize)).bounds().left();
        assert!((header - cell).abs() <= px(0.5), "{header:?} != {cell:?}");
    })
    .unwrap();

    let saved = Settings::load(&dir.path().join("settings")).columns;
    assert!(saved.shows(Column::Author) && saved.shows(Column::Date));
    let (handle, _view) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("header-author").visible());
        assert!(window.try_find("header-sha").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn gear_and_right_click_open_the_column_menu(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _view) = open(cx, dir.path());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        window.click("columns-menu", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
        window.press("escape", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        window.right_click("commit-header", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
    })
    .unwrap();
}
