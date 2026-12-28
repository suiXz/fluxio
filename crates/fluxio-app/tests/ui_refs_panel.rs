mod common;

use common::open_demo;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

#[gpui_kit::test]
fn sections_show_counts(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("section:Local").label(), Some("Local 8"));
        assert_eq!(window.find("section:Remote").label(), Some("Remote 2"));
        assert_eq!(window.find("section:Stashes").label(), Some("Stashes 2"));
        assert_eq!(window.find("section:Tags").label(), Some("Tags 2"));
        assert!(window.find("ref:main").visible());
        assert!(window.try_find("ref:feature/export").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_a_ref_selects_and_reveals_its_commit(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let add_config = cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .position(|c| c.summary == "Add config")
            .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("ref:v0.1", cx);
    })
    .unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).selected_row(), Some(add_config)));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find(("commit-row", add_config)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn filter_narrows_the_tree(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("refs-filter", cx);
        window.input("export", cx);
        window.render_frame(cx);
        assert!(window.try_find("ref:gh-pages").is_none());
        assert!(window.find("ref:feature/export").visible());
        assert!(window.find("ref:origin/feature/export").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn cmd_j_toggles_the_panel(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| window.press("secondary-j", cx))
        .unwrap();
    cx.update(|cx| assert!(!view.read(cx).refs_panel_visible()));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("refs-panel").is_none());
        window.press("secondary-j", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(view.read(cx).refs_panel_visible()));
}

#[gpui_kit::test]
fn section_rows_span_the_panel(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = common::open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let panel = window.find("refs-panel").bounds().size.width;
        let section = window.find("section:Local").bounds().size.width;
        assert!(
            section >= panel - gpui_kit::px(1.),
            "{section:?} < {panel:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_a_section_folds_and_unfolds_it(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    for shown in [false, true] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("section-title:Local", cx);
            window.render_frame(cx);
            assert_eq!(window.try_find("ref:main").is_some(), shown);
            assert!(window.find("section:Remote").visible());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn clicking_a_folder_opens_and_closes_it(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    for shown in [true, false] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("folder:Local:feature", cx);
            window.render_frame(cx);
            assert_eq!(window.try_find("ref:feature/export").is_some(), shown);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn cmd_alt_f_shows_the_panel_and_types_in_its_filter(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.press("secondary-j", cx);
        window.render_frame(cx);
        window.press("secondary-alt-f", cx);
    })
    .unwrap();
    cx.update(|cx| assert!(view.read(cx).refs_panel_visible()));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("export", cx);
        window.render_frame(cx);
        assert!(window.try_find("ref:gh-pages").is_none());
        assert!(window.find("ref:feature/export").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_closed_folder_says_how_many_branches_it_holds(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("count:Local:topic").label(), Some("3"));
        window.click("folder:Local:topic", cx);
        window.render_frame(cx);
        assert!(window.try_find("count:Local:topic").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_section_stands_apart_from_the_one_above(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let bounds = |id: &'static str| window.find(id).bounds();
        // Two rows of a section touch.
        let between_rows = bounds("ref:v0.1").top() - bounds("ref:v1.0").bottom();
        let above_section = bounds("section:Tags").top() - bounds("section:Stashes").bottom();
        // The two stashes are between both titles.
        let two_rows = bounds("ref:v1.0").size.height * 2.;
        assert!(between_rows < gpui_kit::px(1.), "{between_rows:?}");
        assert!(
            above_section > two_rows + gpui_kit::px(8.),
            "{above_section:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_number_of_local_branches_stays_beside_the_button(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, _view) = open_demo(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        // The number stays beside the button that chooses the merged branches.
        let button = window.find("pick-merged").bounds();
        let section = window.find("section:Local").bounds();
        assert!(button.right() < section.right() - gpui_kit::px(24.));
    })
    .unwrap();
}
