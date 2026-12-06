mod common;

use std::path::Path;

use common::{by_summary, git, shared_demo};
use fluxio_core::ChangeStatus::{Added, Deleted, Modified, Renamed};
use fluxio_core::{ChangeStatus, CommitId, ReadError, RepositoryReader};
use fluxio_git::GixRepository;

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    dir
}

fn write(dir: &Path, name: &str, content: &str) {
    std::fs::write(dir.join(name), content).unwrap();
}

fn commit(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Long enough for git to see a renamed and edited file as the same one.
fn body(last: &str) -> String {
    let lines: String = (0..20).map(|i| format!("line {i}\n")).collect();
    format!("{lines}{last}\n")
}

/// History of `path` from the commit named `from`; also checks that every revision has a diff.
fn history(dir: &Path, from: &str, path: &str) -> Vec<(String, String, ChangeStatus)> {
    let repo = GixRepository::open(dir).unwrap();
    let from = by_summary(&repo.commits().unwrap(), from).id.clone();
    let revisions = repo.file_history(&from, path).unwrap();
    for revision in &revisions {
        repo.file_diff(&revision.commit.id, &revision.path)
            .unwrap_or_else(|err| panic!("{}: {err}", revision.commit.summary));
    }
    revisions
        .into_iter()
        .map(|r| (r.commit.summary, r.path, r.status))
        .collect()
}

fn entry(summary: &str, path: &str, status: ChangeStatus) -> (String, String, ChangeStatus) {
    (summary.to_owned(), path.to_owned(), status)
}

#[test]
fn lists_the_commits_that_changed_the_file_newest_first() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add a");
    write(dir, "b.txt", "b\n");
    commit(dir, "add b");
    write(dir, "a.txt", "2\n");
    commit(dir, "edit a");
    let expected = vec![
        entry("edit a", "a.txt", Modified),
        entry("add a", "a.txt", Added),
    ];
    assert_eq!(history(dir, "edit a", "a.txt"), expected);
    assert_eq!(
        history(dir, "add a", "a.txt"),
        expected,
        "newer commits too"
    );
}

#[test]
fn follows_renames_in_both_directions() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "old.txt", &body("1"));
    commit(dir, "add");
    git(dir, &["mv", "old.txt", "middle.txt"]);
    write(dir, "middle.txt", &body("2"));
    commit(dir, "rename");
    git(dir, &["mv", "middle.txt", "new.txt"]);
    commit(dir, "rename again");
    write(dir, "new.txt", &body("3"));
    commit(dir, "edit");
    let expected = vec![
        entry("edit", "new.txt", Modified),
        entry("rename again", "new.txt", Renamed),
        entry("rename", "middle.txt", Renamed),
        entry("add", "old.txt", Added),
    ];
    assert_eq!(history(dir, "edit", "new.txt"), expected);
    assert_eq!(history(dir, "rename", "middle.txt"), expected);
    assert_eq!(history(dir, "add", "old.txt"), expected);
}

#[test]
fn a_deleted_then_recreated_file_keeps_its_whole_history() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add");
    git(dir, &["rm", "-q", "a.txt"]);
    git(dir, &["commit", "-q", "-m", "delete"]);
    write(dir, "a.txt", "completely different\n");
    commit(dir, "add back");
    assert_eq!(
        history(dir, "delete", "a.txt"),
        vec![
            entry("add back", "a.txt", Added),
            entry("delete", "a.txt", Deleted),
            entry("add", "a.txt", Added),
        ]
    );
}

#[test]
fn a_merge_is_listed_only_when_it_changes_the_file_itself() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add");
    git(dir, &["switch", "-q", "-c", "side"]);
    write(dir, "a.txt", "side\n");
    commit(dir, "side edit");
    git(dir, &["switch", "-q", "main"]);
    write(dir, "b.txt", "b\n");
    commit(dir, "other file");
    git(
        dir,
        &["merge", "-q", "--no-ff", "-m", "clean merge", "side"],
    );
    let clean = vec![
        entry("side edit", "a.txt", Modified),
        entry("add", "a.txt", Added),
    ];
    assert_eq!(history(dir, "clean merge", "a.txt"), clean);

    git(dir, &["switch", "-q", "-c", "left"]);
    write(dir, "a.txt", "left\n");
    commit(dir, "left edit");
    git(dir, &["switch", "-q", "main"]);
    write(dir, "a.txt", "right\n");
    commit(dir, "right edit");
    git(
        dir,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-s",
            "ours",
            "--no-commit",
            "left",
        ],
    );
    write(dir, "a.txt", "left and right\n");
    commit(dir, "resolved merge");
    let mut resolved = history(dir, "resolved merge", "a.txt");
    assert_eq!(
        resolved.remove(0),
        entry("resolved merge", "a.txt", Modified)
    );
    let mut sides = vec![resolved.remove(0).0, resolved.remove(0).0];
    sides.sort();
    assert_eq!(sides, vec!["left edit", "right edit"]);
    assert_eq!(resolved, clean);
}

#[test]
fn a_commit_outside_the_current_branch_adds_its_own_history() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add");
    git(dir, &["switch", "-q", "-c", "side"]);
    write(dir, "a.txt", "side\n");
    commit(dir, "side edit");
    git(dir, &["switch", "-q", "main"]);
    write(dir, "a.txt", "main\n");
    commit(dir, "main edit");
    assert_eq!(history(dir, "main edit", "a.txt").len(), 2);
    let from_side: Vec<String> = history(dir, "side edit", "a.txt")
        .into_iter()
        .map(|(summary, ..)| summary)
        .collect();
    assert_eq!(from_side.len(), 3);
    assert!(from_side.contains(&"side edit".to_owned()));
    assert_eq!(from_side[2], "add");
}

#[test]
fn the_index_commit_of_a_stash_is_not_listed() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add");
    write(dir, "a.txt", "2\n");
    git(dir, &["add", "a.txt"]);
    git(dir, &["stash", "push", "-q", "-m", "wip"]);
    assert_eq!(
        history(dir, "On main: wip", "a.txt"),
        vec![
            entry("On main: wip", "a.txt", Modified),
            entry("add", "a.txt", Added),
        ]
    );
}

#[test]
fn unknown_file_has_no_history_and_unknown_commit_is_an_error() {
    let dir = repository();
    let dir = dir.path();
    write(dir, "a.txt", "1\n");
    commit(dir, "add");
    assert!(history(dir, "add", "nope.txt").is_empty());
    let repo = GixRepository::open(dir).unwrap();
    let missing = CommitId::new("0123456789012345678901234567890123456789");
    assert!(matches!(
        repo.file_history(&missing, "a.txt"),
        Err(ReadError::CommitNotFound(_))
    ));
}

#[test]
fn matches_git_log_on_the_demo_repository() {
    let demo = shared_demo();
    let repo = GixRepository::open(demo).unwrap();
    let head = repo.head().unwrap().target().unwrap().clone();
    let files = git(demo, &["ls-files"]);
    assert!(files.lines().count() > 5);
    for path in files.lines() {
        let expected = git(demo, &["log", "--follow", "--format=%H", "--", path]);
        let found: Vec<String> = repo
            .file_history(&head, path)
            .unwrap()
            .iter()
            .map(|r| r.commit.id.to_string())
            .collect();
        assert_eq!(found, expected.lines().collect::<Vec<_>>(), "{path}");
    }
}
