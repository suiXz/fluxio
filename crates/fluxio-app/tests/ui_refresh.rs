mod common;

use std::sync::Arc;

use common::{git, open_demo, open_repo};
use fluxio_app::ui::repo_view::RepoView;
use futures::channel::mpsc;
use gpui_kit::{Entity, TestAppContext};

fn selected_summary(cx: &mut TestAppContext, view: &Entity<RepoView>) -> String {
    cx.update(|cx| {
        let v = view.read(cx);
        v.snapshot().unwrap().commits[v.selected_row().unwrap()]
            .summary
            .clone()
    })
}

fn feed(cx: &mut TestAppContext, view: &Entity<RepoView>) -> mpsc::UnboundedSender<()> {
    let (tx, rx) = mpsc::unbounded();
    cx.update(|cx| view.update(cx, |view, cx| view.watch_changes(rx, None, cx)));
    tx
}

#[gpui_kit::test]
fn refresh_keeps_the_selected_commit(cx: &mut TestAppContext) {
    let (_dir, demo, _handle, view) = open_demo(cx);
    let tx = feed(cx, &view);
    let row = cx.update(|cx| {
        view.read(cx)
            .snapshot()
            .unwrap()
            .commits
            .iter()
            .position(|c| c.summary == "Fix date format")
            .unwrap()
    });
    cx.update(|cx| view.update(cx, |view, cx| view.select_row(row, cx)));
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "New work"]);
    tx.unbounded_send(()).unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).snapshot().unwrap().commits.len(), 25));
    assert_eq!(selected_summary(cx, &view), "Fix date format");
}

#[gpui_kit::test]
fn refresh_falls_back_to_head_when_the_commit_is_gone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "first"],
    );
    git(
        dir.path(),
        &["commit", "-q", "--allow-empty", "-m", "second"],
    );
    let reader = Arc::new(fluxio_git::GixRepository::open(dir.path()).unwrap());
    let (_handle, view) = open_repo(cx, reader, dir.path(), &dir.path().join("settings"));
    let tx = feed(cx, &view);
    assert_eq!(selected_summary(cx, &view), "second");
    git(
        dir.path(),
        &["commit", "-q", "--amend", "--allow-empty", "-m", "Amended"],
    );
    tx.unbounded_send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(selected_summary(cx, &view), "Amended");
}
