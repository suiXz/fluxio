mod common;

use common::{by_summary, git, shared_demo};
use fluxio_core::{
    ChangeStatus, CommitDetails, CommitId, DiffLine, FileChange, FileDiff, Hunk, LineEnding,
    LineKind, ReadError, RepositoryReader,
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
        is_missing: false,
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

/// Diff of `file.txt` between two commits holding `before` then `after`.
fn file_diff(before: &[u8], after: &[u8]) -> FileDiff {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (content, message) in [(before, "before"), (after, "after")] {
        std::fs::write(dir.path().join("file.txt"), content).unwrap();
        git(dir.path(), &["add", "file.txt"]);
        git(dir.path(), &["commit", "-q", "-m", message]);
    }
    let repo = GixRepository::open(dir.path()).unwrap();
    let id = by_summary(&repo.commits().unwrap(), "after").id.clone();
    repo.file_diff(&id, "file.txt").unwrap()
}

fn diff_lines(before: &[u8], after: &[u8]) -> Vec<DiffLine> {
    let hunks = file_diff(before, after).hunks.into_iter();
    hunks.flat_map(|hunk| hunk.lines).collect()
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

#[test]
fn a_diff_carries_the_lines_hidden_around_its_hunks() {
    let numbered = |changed: &[usize]| -> String {
        let line = |i: usize| match changed.contains(&i) {
            true => format!("changed {i}\nadded {i}\n"),
            false => format!("line {i}\n"),
        };
        (1..=40).map(line).collect()
    };
    let diff = file_diff(numbered(&[]).as_bytes(), numbered(&[10, 30]).as_bytes());
    let hidden: Vec<_> = (diff.gaps.iter())
        .map(|gap| (gap.old_start, gap.new_start, gap.line_count()))
        .collect();
    assert_eq!(hidden, vec![(1, 1, 6), (14, 15, 13), (34, 36, 7)]);
    let lines = diff.gaps[1].lines();
    assert_eq!(
        lines[0],
        line(LineKind::Context, Some(14), Some(15), "line 14")
    );
    assert_eq!(
        lines[12],
        line(LineKind::Context, Some(26), Some(27), "line 26")
    );
}

#[test]
fn every_line_of_a_file_is_in_a_hunk_or_in_a_gap() {
    // Long enough to be compared in the other way.
    let long: String = (0..12_000).map(|i| format!("line {i}\n")).collect();
    let changed = long.replace("7\n", "seven\n").replace("5\n", "");
    let cases: [(&str, &str); 5] = [
        (&long, &changed),
        ("a\nb\nc\nd\ne\nf\ng\nh\n", "a\nb\nc\nd\ne\nf\ng\nH"),
        (
            "a\r\nb\r\nc\r\nd\r\ne\r\nf\r\n",
            "b\r\nc\r\nd\r\ne\r\nf\r\n",
        ),
        ("", "a\nb"),
        ("a\nb\n", ""),
    ];
    for (before, after) in cases {
        let diff = file_diff(before.as_bytes(), after.as_bytes());
        assert_eq!(diff.gaps.len(), diff.hunks.len() + 1);
        for (old, text) in [(true, before), (false, after)] {
            let of_hunks = diff.hunks.iter().map(|hunk| hunk.lines.clone());
            let of_gaps = diff.gaps.iter().map(|gap| gap.lines());
            let mut lines: Vec<_> = of_hunks.chain(of_gaps).flatten().collect();
            lines.retain(|line| if old { line.old_line } else { line.new_line }.is_some());
            lines.sort_by_key(|line| if old { line.old_line } else { line.new_line });
            let found: Vec<_> = lines.into_iter().map(|line| line.content).collect();
            assert_eq!(found, text.lines().collect::<Vec<_>>());
        }
    }
}
