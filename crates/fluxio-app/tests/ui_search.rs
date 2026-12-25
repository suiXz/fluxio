mod common;

use common::open_demo;
use fluxio_app::ui::search_bar::count_label;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

#[gpui_kit::test]
fn typing_a_query_selects_the_first_match(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-f", cx);
        window.render_frame(cx);
        window.input("report", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-count").label(), Some("1/5"));
    })
    .unwrap();
    let first = cx.update(|cx| {
        let v = view.read(cx);
        let row = v.selected_row().unwrap();
        v.snapshot().unwrap().commits[row].summary.clone()
    });
    assert_eq!(first, "Report polish");
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-count").label(), Some("2/5"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_closes_the_search(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-f", cx);
        window.render_frame(cx);
        assert!(window.find("search-bar").visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("search-bar").is_none());
    })
    .unwrap();
    cx.update(|cx| assert!(view.read(cx).search().is_none()));
}

#[test]
fn no_match_reads_zero_results() {
    assert_eq!(count_label(None, 0), "0 results");
    assert_eq!(count_label(Some(1), 5), "2/5");
}

#[gpui_kit::test]
fn arrows_in_the_search_field_move_between_matches(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-f", cx);
        window.render_frame(cx);
        window.input("report", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let count = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.find("search-count").label().map(str::to_owned)
        })
        .unwrap()
    };
    assert_eq!(count(cx).as_deref(), Some("1/5"));
    for (key, expected) in [("down", "2/5"), ("down", "3/5"), ("up", "2/5")] {
        cx.update_window(handle, |_, window, cx| window.press(key, cx))
            .unwrap();
        cx.run_until_parked();
        assert_eq!(count(cx).as_deref(), Some(expected), "after {key}");
    }
}
