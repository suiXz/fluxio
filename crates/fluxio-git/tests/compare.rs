mod common;

use common::{by_summary, git};
use fluxio_core::{ChangeStatus, CommitId, LineKind, ReadError, RepositoryReader};
use fluxio_git::GixRepository;

/// Three commits: `one` (a.txt = 1), `two` (a.txt = 2, b.txt added), `three` (a.txt = 3).
fn history() -> (tempfile::TempDir, GixRepository) {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let steps: [(&str, &[(&str, &str)]); 3] = [
        ("one", &[("a.txt", "1\n")]),
        ("two", &[("a.txt", "2\n"), ("b.txt", "b\n")]),
        ("three", &[("a.txt", "3\n")]),
    ];
    for (message, files) in steps {
        for (name, content) in files {
            std::fs::write(dir.path().join(name), content).unwrap();
            git(dir.path(), &["add", name]);
        }
        git(dir.path(), &["commit", "-q", "-m", message]);
    }
    let repo = GixRepository::open(dir.path()).unwrap();
    (dir, repo)
}

fn id(repo: &GixRepository, summary: &str) -> CommitId {
    by_summary(&repo.commits().unwrap(), summary).id.clone()
}

#[test]
fn compare_lists_every_change_between_two_commits() {
    let (_dir, repo) = history();
    let changes = repo
        .compare(&id(&repo, "one"), &id(&repo, "three"))
        .unwrap();
    let summary: Vec<_> = changes
        .iter()
        .map(|c| (c.path.as_str(), c.status, c.additions, c.deletions))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("a.txt", ChangeStatus::Modified, 1, 1),
            ("b.txt", ChangeStatus::Added, 1, 0),
        ]
    );
}

#[test]
fn compare_the_other_way_round_reverses_the_changes() {
    let (_dir, repo) = history();
    let changes = repo
        .compare(&id(&repo, "three"), &id(&repo, "one"))
        .unwrap();
    assert_eq!(changes[1].path, "b.txt");
    assert_eq!(changes[1].status, ChangeStatus::Deleted);
}

#[test]
fn compare_file_diff_skips_the_commits_in_between() {
    let (_dir, repo) = history();
    let diff = repo
        .compare_file_diff(&id(&repo, "one"), &id(&repo, "three"), "a.txt")
        .unwrap();
    let lines: Vec<_> = diff.hunks[0]
        .lines
        .iter()
        .map(|l| (l.kind, l.content.as_str()))
        .collect();
    assert_eq!(
        lines,
        vec![(LineKind::Removed, "1"), (LineKind::Added, "3")]
    );
}

#[test]
fn comparing_a_commit_with_itself_changes_nothing() {
    let (_dir, repo) = history();
    let two = id(&repo, "two");
    assert!(repo.compare(&two, &two).unwrap().is_empty());
}

#[test]
fn unknown_commit_or_unchanged_file_is_an_error() {
    let (_dir, repo) = history();
    let (one, three) = (id(&repo, "one"), id(&repo, "three"));
    let missing = CommitId::new("0123456789012345678901234567890123456789");
    assert!(matches!(
        repo.compare(&missing, &three),
        Err(ReadError::CommitNotFound(_))
    ));
    assert!(matches!(
        repo.compare_file_diff(&one, &three, "nope.txt"),
        Err(ReadError::FileNotInCommit { .. })
    ));
}
