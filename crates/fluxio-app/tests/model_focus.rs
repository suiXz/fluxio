//! The graph reduced to the current branch and its base.

mod common;

use std::path::Path;

use common::git;
use fluxio_app::model::focus::Focus;
use fluxio_app::model::snapshot::{RepoSnapshot, Shape};
use fluxio_git::GixRepository;

/// An empty commit, at its own time: the order of the graph depends on it.
fn commit(root: &Path, at: u32, args: &[&str]) {
    let date = format!("@{} +0000", 1_700_000_000 + at * 60);
    let status = std::process::Command::new("git")
        .current_dir(root)
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_AUTHOR_DATE", &date)
        .args(args)
        .output()
        .unwrap();
    assert!(status.status.success(), "{args:?}");
}

/// `main` had `topic` merged, then `work` left it, before one more commit of each. `side` is apart.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Dana"]);
    git(root, &["config", "user.email", "dana@example.test"]);
    let add = |at, message| commit(root, at, &["commit", "-q", "--allow-empty", "-m", message]);
    let go = |args: &[&str]| {
        git(root, &[&["switch", "-q"], args].concat());
    };
    add(0, "first");
    go(&["-c", "topic"]);
    add(1, "topic 1");
    add(2, "topic 2");
    go(&["main"]);
    add(3, "second");
    commit(
        root,
        4,
        &["merge", "-q", "--no-ff", "-m", "merge topic", "topic"],
    );
    go(&["-c", "work"]);
    add(5, "work 1");
    go(&["-c", "side", "topic"]);
    add(6, "side 1");
    go(&["main"]);
    add(7, "third");
    go(&["work"]);
    add(8, "work 2");
    dir
}

fn read(root: &Path, focus: Focus) -> RepoSnapshot {
    let shape = Shape {
        focus: Some(focus),
        ..Shape::default()
    };
    let reader = GixRepository::open(root).unwrap();
    let read = RepoSnapshot::load_shaped(&reader, &shape, None, &mut |_| {}).unwrap();
    assert!(read.has_shape(&shape));
    // The same when the graph is there already.
    let shaped = RepoSnapshot::load(&reader).unwrap().shaped(&shape);
    assert_eq!(summaries(&shaped), summaries(&read));
    // And back.
    let whole = read.shaped(&Shape::default());
    assert!(whole.focused().is_none() && whole.commits.len() == whole.all_commits().len());
    read
}

fn summaries(snapshot: &RepoSnapshot) -> Vec<String> {
    snapshot.commits.iter().map(|c| c.summary.clone()).collect()
}

fn based_on(base: &str) -> Focus {
    Focus {
        bases: [("refs/heads/work".to_owned(), format!("refs/heads/{base}"))].into(),
        ..Focus::default()
    }
}

const REDUCED: [&str; 6] = [
    "work 2",
    "third",
    "work 1",
    "merge topic",
    "second",
    "first",
];

#[test]
fn the_branch_and_its_base_stay_with_the_merged_ones_folded() {
    let dir = repo();
    let reduced = read(dir.path(), Focus::default());
    assert_eq!(summaries(&reduced), REDUCED);
    let focused = reduced.focused().unwrap();
    assert_eq!(focused.branch.as_ref().unwrap().name, "work");
    assert_eq!(focused.base.as_ref().unwrap().name, "main");
    assert_eq!(focused.since, 2);
    let folded: Vec<usize> = (0..REDUCED.len()).map(|row| reduced.folded(row)).collect();
    assert_eq!(folded, [0, 0, 0, 2, 0, 0]);
    // The merge has no line to what it hides.
    assert_eq!(reduced.graph.width(), 2);
    assert_eq!(reduced.commits[3].parents.len(), 2, "it is a merge still");
}

#[test]
fn the_merged_branches_can_be_shown() {
    let dir = repo();
    let focus = Focus {
        merged: true,
        ..Focus::default()
    };
    let shown = read(dir.path(), focus);
    let all = summaries(&shown);
    assert_eq!(all.len(), REDUCED.len() + 2);
    assert!(!all.contains(&"side 1".to_owned()));
    assert_eq!(shown.folded(3), 0);
}

#[test]
fn another_base_can_be_chosen() {
    let dir = repo();
    let reduced = read(dir.path(), based_on("side"));
    let focused = reduced.focused().unwrap();
    assert_eq!(focused.base.as_ref().unwrap().name, "side");
    assert_eq!(focused.found.as_ref().unwrap().name, "main");
    // What `side` does not have: `second`, the merge, and the two of the branch.
    assert_eq!(focused.since, 4);
    assert!(!summaries(&reduced).contains(&"third".to_owned()));
    // A base that is gone, or the branch itself, gives way to the one found.
    for base in ["nowhere", "work"] {
        let reduced = read(dir.path(), based_on(base));
        assert_eq!(summaries(&reduced), REDUCED);
    }
}

#[test]
fn a_main_branch_has_no_base() {
    let dir = repo();
    git(dir.path(), &["switch", "-q", "main"]);
    let reduced = read(dir.path(), Focus::default());
    assert_eq!(
        summaries(&reduced),
        ["third", "merge topic", "second", "first"]
    );
    assert!(reduced.focused().unwrap().base.is_none());
    assert_eq!(reduced.graph.width(), 1);
}

#[test]
fn a_head_on_no_branch_keeps_the_base() {
    let dir = repo();
    git(dir.path(), &["switch", "-q", "--detach", "side"]);
    let reduced = read(dir.path(), Focus::default());
    let focused = reduced.focused().unwrap();
    assert!(focused.branch.is_none());
    assert_eq!((focused.since, reduced.head_row()), (1, Some(1)));
    // It left from a merged branch: the line between them stays.
    let all = summaries(&reduced);
    assert!(all.contains(&"topic 2".to_owned()) && all.contains(&"topic 1".to_owned()));
}

#[test]
fn the_closest_main_branch_is_the_base() {
    let dir = repo();
    let root = dir.path();
    git(root, &["branch", "master", "main~2"]);
    let base = |root| read(root, Focus::default()).focused().unwrap().base.clone();
    assert_eq!(base(root).unwrap().name, "main");
    git(root, &["branch", "-f", "master", "work~1"]);
    assert_eq!(base(root).unwrap().name, "master");
    // Without any main branch, only the branch stays.
    git(root, &["branch", "-D", "master"]);
    git(root, &["branch", "-m", "main", "other"]);
    let alone = read(root, Focus::default());
    assert!(alone.focused().unwrap().base.is_none());
    assert_eq!(alone.commits.len(), 7);
}

#[test]
fn the_remote_branches_of_both_stay() {
    let dir = repo();
    let root = dir.path();
    git(
        root,
        &["remote", "add", "origin", "https://example.test/r.git"],
    );
    git(root, &["update-ref", "refs/remotes/origin/work", "side"]);
    git(root, &["config", "branch.work.remote", "origin"]);
    git(root, &["config", "branch.work.merge", "refs/heads/work"]);
    let reduced = read(root, Focus::default());
    assert!(summaries(&reduced).contains(&"side 1".to_owned()));
    // Without a local one, the base is the one of the remote.
    git(root, &["update-ref", "refs/remotes/origin/main", "main"]);
    git(root, &["branch", "-D", "main"]);
    let reduced = read(root, Focus::default());
    let base = reduced.focused().unwrap().base.clone();
    assert_eq!(base.unwrap().name, "origin/main");
}

#[test]
fn a_stash_goes_with_its_commit() {
    let dir = repo();
    let root = dir.path();
    let stash = |name: &str| {
        std::fs::write(root.join("new.txt"), name).unwrap();
        git(root, &["stash", "push", "-q", "-u", "-m", name]);
    };
    stash("here");
    git(root, &["switch", "-q", "side"]);
    stash("there");
    git(root, &["switch", "-q", "work"]);
    let all = summaries(&read(root, Focus::default()));
    let has = |name: &str| all.iter().any(|summary| summary.ends_with(name));
    assert!(has("here") && !has("there"));
}

#[test]
fn a_branch_without_commits_reduces_nothing() {
    let dir = repo();
    git(dir.path(), &["switch", "-q", "--orphan", "fresh"]);
    let shape = Shape {
        focus: Some(Focus::default()),
        ..Shape::default()
    };
    let reader = GixRepository::open(dir.path()).unwrap();
    let read = RepoSnapshot::load_shaped(&reader, &shape, None, &mut |_| {}).unwrap();
    assert!(read.focused().is_none() && read.has_shape(&shape));
    assert_eq!(read.commits.len(), 9);
}
