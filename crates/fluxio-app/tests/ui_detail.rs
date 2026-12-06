mod common;

use common::open_demo;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};

use fluxio_app::ui::repo_view::RepoView;

fn row_of(cx: &mut TestAppContext, view: &Entity<RepoView>, summary: &str) -> usize {
    cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .position(|c| c.summary == summary)
            .unwrap()
    })
}

fn select(cx: &mut TestAppContext, view: &Entity<RepoView>, row: usize) {
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn merge_shows_both_parents_and_first_parent_changes(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let merge = row_of(cx, &view, "Merge branch 'feature/login'");
    select(cx, &view, merge);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let parents = window.find("detail-parents").label().unwrap().to_owned();
        assert_eq!(parents.split(", ").count(), 2, "{parents}");
        assert_eq!(
            window.find(("detail-file", 0usize)).label(),
            Some("src/login.php")
        );
        assert_eq!(window.find("detail-summary").label(), Some("1 ajouté"));
        assert_eq!(window.find("detail-author").label(), Some("Alice Martin"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn stash_shows_one_parent_and_a_clean_message(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    select(cx, &view, 1);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("detail-message").label(), Some("WIP notes"));
        let parents = window.find("detail-parents").label().unwrap().to_owned();
        assert_eq!(parents.split(", ").count(), 1, "{parents}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_late_detail_does_not_override_a_newer_selection(cx: &mut TestAppContext) {
    let (_dir, _demo, _handle, view) = open_demo(cx);
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.select_row(5, cx);
            view.select_row(6, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let v = view.read(cx);
        let expected = &v.snapshot().unwrap().commits[6].id;
        assert_eq!(&v.detail().unwrap().commit.id, expected);
    });
}
