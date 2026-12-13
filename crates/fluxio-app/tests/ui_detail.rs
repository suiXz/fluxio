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
        assert_eq!(window.find("detail-summary").label(), Some("1 added"));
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

#[gpui_kit::test]
fn long_messages_and_paths_leave_the_files_in_view(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    common::git(dir.path(), &["init", "-q", "-b", "main"]);
    let name = format!("{}.txt", "long".repeat(30));
    std::fs::write(dir.path().join(&name), "a\n").unwrap();
    common::git(dir.path(), &["add", "-A"]);
    let message = "A long message\n".repeat(80);
    common::git(dir.path(), &["commit", "-q", "-m", &message]);
    let reader = std::sync::Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let settings = dir.path().join("settings");
    let (handle, _view) = common::open_repo(cx, reader, dir.path(), &settings);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let panel = window.find("detail-panel").bounds();
        let file = window.find(("detail-file", 0usize)).bounds();
        assert!(file.bottom() <= panel.bottom(), "{file:?} below {panel:?}");
        assert!(
            file.right() <= panel.right(),
            "{file:?} wider than {panel:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn tags_on_the_commit_show_with_their_message(cx: &mut TestAppContext) {
    let (_dir, _demo, handle, view) = open_demo(cx);
    let (annotated, light) = cx.update(|cx| {
        let snapshot = view.read(cx).snapshot().unwrap();
        let row = |name: &str| {
            let commit = snapshot.tag(name).unwrap().commit.clone().unwrap();
            snapshot.row_of(&commit).unwrap()
        };
        (row("v1.0"), row("v0.1"))
    });
    select(cx, &view, annotated);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("detail-tag", 0usize)).label(), Some("v1.0"));
        let message = window.find(("detail-tag-message", 0usize));
        assert_eq!(message.label(), Some("Release 1.0"));
    })
    .unwrap();
    select(cx, &view, light);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(("detail-tag", 0usize)).label(), Some("v0.1"));
        assert!(window.try_find(("detail-tag-message", 0usize)).is_none());
    })
    .unwrap();
}
