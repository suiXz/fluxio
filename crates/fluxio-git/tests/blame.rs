mod common;

use std::path::Path;

use common::{by_summary, git, shared_demo};
use fluxio_core::{CommitId, FileBlame, ReadError, RepositoryReader};
use fluxio_git::GixRepository;

fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    dir
}

fn commit(dir: &Path, file: &str, content: &[u8], message: &str) {
    std::fs::write(dir.join(file), content).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

fn read(dir: &Path, at: &str, path: &str) -> FileBlame {
    let repo = GixRepository::open(dir).unwrap();
    let id = by_summary(&repo.commits().unwrap(), at).id.clone();
    repo.blame(&id, path).unwrap()
}

/// Each line with the summary of its commit and the file's name in it.
fn lines(blame: &FileBlame) -> Vec<(&str, &str, &str)> {
    blame
        .lines
        .iter()
        .map(|line| {
            let origin = &blame.origins[line.origin.unwrap()];
            (
                line.content.as_str(),
                origin.commit.summary.as_str(),
                origin.path.as_str(),
            )
        })
        .collect()
}

#[test]
fn each_line_has_the_last_commit_that_changed_it() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "a.txt", b"one\ntwo\nthree\n", "add");
    commit(dir, "a.txt", b"one\nTWO\nthree\nfour", "edit");
    assert_eq!(
        lines(&read(dir, "edit", "a.txt")),
        [
            ("one", "add", "a.txt"),
            ("TWO", "edit", "a.txt"),
            ("three", "add", "a.txt"),
            ("four", "edit", "a.txt"),
        ]
    );
    assert_eq!(
        lines(&read(dir, "add", "a.txt")),
        [
            ("one", "add", "a.txt"),
            ("two", "add", "a.txt"),
            ("three", "add", "a.txt"),
        ],
        "as of an older commit"
    );
}

#[test]
fn a_renamed_file_keeps_the_origin_of_its_lines() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "old.txt", b"one\r\ntwo\r\nthree\r\nfour\r\n", "add");
    git(dir, &["mv", "old.txt", "new.txt"]);
    commit(dir, "new.txt", b"one\r\ntwo\r\nthree\r\nFOUR\r\n", "rename");
    assert_eq!(
        lines(&read(dir, "rename", "new.txt")),
        [
            ("one", "add", "old.txt"),
            ("two", "add", "old.txt"),
            ("three", "add", "old.txt"),
            ("FOUR", "rename", "new.txt"),
        ]
    );
}

#[test]
fn a_deleted_file_is_read_as_it_was_just_before() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "a.txt", b"one\n", "add");
    git(dir, &["rm", "-q", "a.txt"]);
    git(dir, &["commit", "-q", "-m", "delete"]);
    assert_eq!(
        lines(&read(dir, "delete", "a.txt")),
        [("one", "add", "a.txt")]
    );
}

#[test]
fn staged_lines_of_a_stash_belong_to_the_stash() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "a.txt", b"one\n", "add");
    std::fs::write(dir.join("a.txt"), "one\nstaged\n").unwrap();
    git(dir, &["add", "a.txt"]);
    git(dir, &["stash", "push", "-q", "-m", "wip"]);
    assert_eq!(
        lines(&read(dir, "On main: wip", "a.txt")),
        [("one", "add", "a.txt"), ("staged", "On main: wip", "a.txt"),]
    );
}

#[test]
fn binary_and_empty_files_have_no_lines() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "logo.png", b"\x89PNG\0\0\n", "logo");
    commit(dir, "empty.txt", b"", "empty");
    let logo = read(dir, "empty", "logo.png");
    assert!(logo.is_binary && logo.lines.is_empty());
    let empty = read(dir, "empty", "empty.txt");
    assert!(!empty.is_binary && empty.lines.is_empty());
}

#[test]
fn the_oldest_commit_of_a_shallow_clone_owns_what_came_before() {
    let dir = repository();
    let origin = dir.path().join("origin");
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    commit(&origin, "a.txt", b"one\n", "first");
    commit(&origin, "a.txt", b"one\ntwo\n", "second");
    commit(&origin, "a.txt", b"one\ntwo\nthree\n", "third");
    let url = format!("file://{}", origin.display());
    git(dir.path(), &["clone", "-q", "--depth", "2", &url, "clone"]);
    assert_eq!(
        lines(&read(&dir.path().join("clone"), "third", "a.txt")),
        [
            ("one", "second", "a.txt"),
            ("two", "second", "a.txt"),
            ("three", "third", "a.txt"),
        ]
    );
}

#[test]
fn unknown_commit_or_file_is_an_error() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "a.txt", b"one\n", "add");
    let repo = GixRepository::open(dir).unwrap();
    let id = by_summary(&repo.commits().unwrap(), "add").id.clone();
    assert!(matches!(
        repo.blame(&id, "nope.txt"),
        Err(ReadError::FileNotInCommit { .. })
    ));
    let missing = CommitId::new("0123456789012345678901234567890123456789");
    assert!(matches!(
        repo.blame(&missing, "a.txt"),
        Err(ReadError::CommitNotFound(_))
    ));
}

#[test]
fn matches_git_blame_on_the_demo_repository() {
    let demo = shared_demo();
    let repo = GixRepository::open(demo).unwrap();
    let head = repo.head().unwrap().target().unwrap().clone();
    for path in git(demo, &["ls-files", "*.php", "*.md", "*.yaml"]).lines() {
        let expected: Vec<String> = git(demo, &["blame", "-l", "--root", "HEAD", "--", path])
            .lines()
            .map(|line| line[..40].to_owned())
            .collect();
        let blame = repo.blame(&head, path).unwrap();
        let found: Vec<String> = blame
            .lines
            .iter()
            .map(|line| blame.origins[line.origin.unwrap()].commit.id.to_string())
            .collect();
        assert!(!found.is_empty(), "{path}");
        assert_eq!(found, expected, "{path}");
    }
}

#[test]
fn lines_that_only_differ_by_a_latin1_letter_are_told_apart() {
    let dir = repository();
    let dir = dir.path();
    commit(dir, "a.txt", b"caf\xe9\nsame\n", "add");
    commit(dir, "a.txt", b"caf\xe8\nsame\n", "edit");
    let blame = read(dir, "edit", "a.txt");
    let summaries: Vec<&str> = lines(&blame)
        .iter()
        .map(|(_, summary, _)| *summary)
        .collect();
    assert_eq!(summaries, ["edit", "add"]);
}
