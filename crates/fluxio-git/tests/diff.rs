mod common;

use common::{by_summary, git, shared_demo};
use fluxio_core::{
    ChangeStatus, CommitDetails, CommitId, DiffLine, FileChange, Hunk, LineEnding, LineKind,
    ReadError, RepositoryReader,
};
use fluxio_git::GixRepository;

fn repo() -> GixRepository {
    GixRepository::open(shared_demo()).unwrap()
}

fn id_of(summary: &str) -> CommitId {
    by_summary(&repo().commits().unwrap(), summary).id.clone()
}

fn details(summary: &str) -> CommitDetails {
    repo().commit_details(&id_of(summary)).unwrap()
}

fn change(path: &str, status: ChangeStatus, additions: u32, deletions: u32) -> FileChange {
    FileChange {
        path: path.into(),
        old_path: None,
        status,
        additions,
        deletions,
        is_binary: false,
        lfs: None,
    }
}

fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, content: &str) -> DiffLine {
    DiffLine {
        kind,
        old_line: old,
        new_line: new,
        content: content.into(),
        ending: LineEnding::Lf,
    }
}

/// Lines of the diff of `file.txt` between two commits holding `before` then `after`.
fn diff_lines(before: &[u8], after: &[u8]) -> Vec<DiffLine> {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (content, message) in [(before, "before"), (after, "after")] {
        std::fs::write(dir.path().join("file.txt"), content).unwrap();
        git(dir.path(), &["add", "file.txt"]);
        git(dir.path(), &["commit", "-q", "-m", message]);
    }
    let repo = GixRepository::open(dir.path()).unwrap();
    let id = by_summary(&repo.commits().unwrap(), "after").id.clone();
    let diff = repo.file_diff(&id, "file.txt").unwrap();
    diff.hunks.into_iter().flat_map(|h| h.lines).collect()
}

#[test]
fn modified_file_counts_lines() {
    assert_eq!(
        details("Validate login input").changes,
        vec![change("src/login.php", ChangeStatus::Modified, 3, 0)]
    );
}

#[test]
fn merge_is_compared_to_first_parent() {
    assert_eq!(
        details("Merge branch 'feature/login'").changes,
        vec![change("src/login.php", ChangeStatus::Added, 7, 0)]
    );
}

#[test]
fn root_commit_is_compared_to_empty_tree() {
    assert_eq!(
        details("Initial commit").changes,
        vec![
            change("README.md", ChangeStatus::Added, 1, 0),
            change("src/app.php", ChangeStatus::Added, 10, 0),
        ]
    );
}

#[test]
fn rename_is_detected() {
    let mut expected = change("config/settings.yaml", ChangeStatus::Renamed, 0, 0);
    expected.old_path = Some("config/app.yaml".into());
    assert_eq!(details("Rename config").changes, vec![expected]);
}

#[test]
fn binary_file_is_flagged() {
    let mut expected = change("assets/logo.png", ChangeStatus::Added, 0, 0);
    expected.is_binary = true;
    assert_eq!(details("Add logo").changes, vec![expected]);
}

#[test]
fn full_message_is_returned() {
    assert_eq!(details("Rename config").message.trim_end(), "Rename config");
}

#[test]
fn file_diff_has_exact_hunk() {
    let diff = repo()
        .file_diff(&id_of("Fix date format"), "src/app.php")
        .unwrap();
    assert_eq!(diff.path, "src/app.php");
    assert!(!diff.is_binary);
    assert_eq!(
        diff.hunks,
        vec![Hunk {
            old_start: 2,
            old_lines: 7,
            new_start: 2,
            new_lines: 7,
            lines: vec![
                line(LineKind::Context, Some(2), Some(2), "// line 2"),
                line(LineKind::Context, Some(3), Some(3), "// line 3"),
                line(LineKind::Context, Some(4), Some(4), "// line 4"),
                line(LineKind::Removed, Some(5), None, "$format = 'd/m/Y';"),
                line(LineKind::Added, None, Some(5), "$format = 'Y-m-d';"),
                line(LineKind::Context, Some(6), Some(6), "// line 6"),
                line(LineKind::Context, Some(7), Some(7), "// line 7"),
                line(LineKind::Context, Some(8), Some(8), "// line 8"),
            ],
        }]
    );
}

#[test]
fn file_diff_of_unchanged_path_fails() {
    let result = repo().file_diff(&id_of("Fix date format"), "README.md");
    assert!(matches!(result, Err(ReadError::FileNotInCommit { .. })));
}

#[test]
fn unknown_commit_fails() {
    let result = repo().commit_details(&CommitId::new("0".repeat(40)));
    assert!(matches!(result, Err(ReadError::CommitNotFound(_))));
}

#[test]
fn missing_final_newline_is_reported() {
    let lines = diff_lines(b"a\nb\nc", b"a\nb\nc\n");
    let changed: Vec<(LineKind, &str, LineEnding)> = lines
        .iter()
        .filter(|l| l.kind != LineKind::Context)
        .map(|l| (l.kind, l.content.as_str(), l.ending))
        .collect();
    assert_eq!(
        changed,
        vec![
            (LineKind::Removed, "c", LineEnding::None),
            (LineKind::Added, "c", LineEnding::Lf),
        ]
    );
}

#[test]
fn crlf_to_lf_is_reported() {
    let lines = diff_lines(b"x\r\n", b"x\n");
    let changed: Vec<(LineKind, &str, LineEnding)> = lines
        .iter()
        .map(|l| (l.kind, l.content.as_str(), l.ending))
        .collect();
    assert_eq!(
        changed,
        vec![
            (LineKind::Removed, "x", LineEnding::CrLf),
            (LineKind::Added, "x", LineEnding::Lf),
        ]
    );
}
