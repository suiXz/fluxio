mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{fingerprint, git, make_demo};
use fluxio_core::{ChangeArea, ChangeStatus, FileChange, LineKind, ReadError, RepositoryReader};
use fluxio_git::GixRepository;

fn write(root: &Path, path: &str, content: impl AsRef<[u8]>) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

/// A repository with `files` committed.
fn repo_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    for (path, content) in files {
        write(dir.path(), path, content);
    }
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "base"]);
    dir
}

fn open(dir: &Path) -> GixRepository {
    GixRepository::open(dir).unwrap()
}

type Summary<'a> = Vec<(&'a str, ChangeStatus, u32, u32)>;

fn summary(changes: &[FileChange]) -> Summary<'_> {
    changes
        .iter()
        .map(|c| (c.path.as_str(), c.status, c.additions, c.deletions))
        .collect()
}

/// Text of the changed lines, with their sign.
fn changed_lines(repo: &GixRepository, area: ChangeArea, path: &str) -> Vec<String> {
    let diff = repo.working_file_diff(area, path).unwrap();
    let lines = diff.hunks.iter().flat_map(|h| &h.lines);
    lines
        .filter_map(|line| match line.kind {
            LineKind::Added => Some(format!("+{}", line.content)),
            LineKind::Removed => Some(format!("-{}", line.content)),
            LineKind::Context => None,
        })
        .collect()
}

#[test]
fn a_clean_repository_has_no_change() {
    let dir = repo_with(&[("a.txt", "1\n")]);
    let changes = open(dir.path()).working_changes().unwrap();
    assert!(changes.is_empty());
}

#[test]
fn changes_are_split_between_unstaged_and_staged() {
    let dir = repo_with(&[
        ("both.txt", "1\n"),
        ("edited.txt", "1\n"),
        ("gone.txt", "1\n2\n"),
        ("staged.txt", "1\n"),
        (".gitignore", "ignored/\n"),
    ]);
    let root = dir.path();
    write(root, "both.txt", "2\n");
    write(root, "staged.txt", "1\n2\n");
    write(root, "added.txt", "new\n");
    git(root, &["add", "both.txt", "staged.txt", "added.txt"]);
    write(root, "both.txt", "3\n");
    write(root, "edited.txt", "1\n2\n3\n");
    write(root, "new/deep/file.txt", "x\n");
    write(root, "new/other.txt", "x\ny\n");
    write(root, "ignored/file.txt", "x\n");
    std::fs::remove_file(root.join("gone.txt")).unwrap();

    let repo = open(root);
    let changes = repo.working_changes().unwrap();
    use ChangeStatus::*;
    assert_eq!(
        summary(&changes.unstaged),
        [
            ("both.txt", Modified, 1, 1),
            ("edited.txt", Modified, 2, 0),
            ("gone.txt", Deleted, 0, 2),
            ("new/deep/file.txt", Added, 1, 0),
            ("new/other.txt", Added, 2, 0),
        ]
    );
    assert_eq!(
        summary(&changes.staged),
        [
            ("added.txt", Added, 1, 0),
            ("both.txt", Modified, 1, 1),
            ("staged.txt", Modified, 1, 0),
        ]
    );
    assert_eq!(changes.file_count(), 7);
    assert_eq!(
        changed_lines(&repo, ChangeArea::Unstaged, "both.txt"),
        ["-2", "+3"]
    );
    assert_eq!(
        changed_lines(&repo, ChangeArea::Staged, "both.txt"),
        ["-1", "+2"]
    );
    assert_eq!(
        changed_lines(&repo, ChangeArea::Unstaged, "gone.txt"),
        ["-1", "-2"]
    );
}

#[test]
fn a_staged_rename_keeps_its_old_path() {
    let dir = repo_with(&[("old.txt", "1\n2\n3\n4\n5\n")]);
    git(dir.path(), &["mv", "old.txt", "new.txt"]);
    let changes = open(dir.path()).working_changes().unwrap();
    assert_eq!(
        summary(&changes.staged),
        [("new.txt", ChangeStatus::Renamed, 0, 0)]
    );
    assert_eq!(changes.staged[0].old_path.as_deref(), Some("old.txt"));
    assert!(changes.unstaged.is_empty());
}

/// Leaves `a.txt` in conflict between `main` ("ours") and `other` ("theirs").
fn conflict() -> tempfile::TempDir {
    let dir = repo_with(&[("a.txt", "base\n")]);
    let root = dir.path();
    for (branch, content) in [("other", "theirs\n"), ("main", "ours\n")] {
        if branch == "other" {
            git(root, &["switch", "-q", "-c", "other"]);
        } else {
            git(root, &["switch", "-q", "main"]);
        }
        write(root, "a.txt", content);
        git(root, &["commit", "-q", "-am", branch]);
    }
    let merge = std::process::Command::new("git")
        .current_dir(root)
        .args(["merge", "-q", "other"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .output()
        .unwrap();
    assert!(!merge.status.success(), "the merge should stop");
    dir
}

#[test]
fn a_conflict_is_listed_once_and_compared_with_our_version() {
    let dir = conflict();
    let repo = open(dir.path());
    let changes = repo.working_changes().unwrap();
    let paths: Vec<_> = changes
        .unstaged
        .iter()
        .map(|c| (&*c.path, c.status))
        .collect();
    assert_eq!(paths, [("a.txt", ChangeStatus::Conflicted)]);
    assert!(changes.staged.is_empty(), "{:?}", changes.staged);
    let lines = changed_lines(&repo, ChangeArea::Unstaged, "a.txt");
    assert!(lines.contains(&"+theirs".to_owned()), "{lines:?}");
    assert!(!lines.contains(&"-base".to_owned()), "{lines:?}");
}

#[test]
fn the_first_commit_of_a_new_repository_can_be_seen() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    write(dir.path(), "a.txt", "1\n");
    write(dir.path(), "b.txt", "1\n");
    git(dir.path(), &["add", "a.txt"]);
    let changes = open(dir.path()).working_changes().unwrap();
    assert_eq!(
        summary(&changes.staged),
        [("a.txt", ChangeStatus::Added, 1, 0)]
    );
    assert_eq!(
        summary(&changes.unstaged),
        [("b.txt", ChangeStatus::Added, 1, 0)]
    );
}

#[test]
fn a_bare_repository_has_no_change() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "--bare", "."]);
    assert!(open(dir.path()).working_changes().unwrap().is_empty());
}

#[test]
fn line_endings_converted_by_git_are_not_changes() {
    let dir = repo_with(&[("a.txt", "1\n2\n")]);
    git(dir.path(), &["config", "core.autocrlf", "true"]);
    write(dir.path(), "a.txt", "1\r\n2\r\n3\r\n");
    let repo = open(dir.path());
    let changes = repo.working_changes().unwrap();
    assert_eq!(
        summary(&changes.unstaged),
        [("a.txt", ChangeStatus::Modified, 1, 0)]
    );
    assert_eq!(changed_lines(&repo, ChangeArea::Unstaged, "a.txt"), ["+3"]);
}

#[test]
fn binary_files_are_not_counted_in_lines() {
    let dir = repo_with(&[]);
    write(dir.path(), "logo.bin", b"\0\x01\n\x02");
    let repo = open(dir.path());
    let change = &repo.working_changes().unwrap().unstaged[0];
    assert!(change.is_binary);
    assert_eq!((change.additions, change.deletions), (0, 0));
    let diff = repo
        .working_file_diff(ChangeArea::Unstaged, "logo.bin")
        .unwrap();
    assert!(diff.is_binary && diff.hunks.is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_shows_its_target_not_the_file_behind_it() {
    let dir = repo_with(&[]);
    let secret = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(secret.path(), "secret\n").unwrap();
    std::os::unix::fs::symlink(secret.path(), dir.path().join("link")).unwrap();
    let repo = open(dir.path());
    assert_eq!(
        changed_lines(&repo, ChangeArea::Unstaged, "link"),
        [format!("+{}", secret.path().display())]
    );
}

#[cfg(unix)]
#[test]
fn a_program_configured_by_the_repository_is_never_run() {
    let dir = repo_with(&[("a.txt", "1\n"), (".gitattributes", "*.txt filter=evil\n")]);
    let root = dir.path();
    let trace = root.join("trace");
    let command = format!("touch '{}'; cat", trace.display());
    git(root, &["config", "filter.evil.clean", &command]);
    git(root, &["config", "filter.evil.process", &command]);
    write(root, "a.txt", "2\n");
    let repo = open(root);
    let changes = repo.working_changes().unwrap();
    assert_eq!(
        summary(&changes.unstaged),
        [("a.txt", ChangeStatus::Modified, 1, 1)]
    );
    assert_eq!(
        changed_lines(&repo, ChangeArea::Unstaged, "a.txt"),
        ["-1", "+2"]
    );
    assert!(!trace.exists(), "the filter was run");
}

#[test]
fn a_submodule_on_another_commit_is_a_change() {
    let library = repo_with(&[("lib.txt", "1\n")]);
    let dir = repo_with(&[]);
    let root = dir.path();
    let url = library.path().to_str().unwrap();
    let add = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        url,
        "lib",
    ];
    git(root, &add);
    git(root, &["commit", "-q", "-m", "Add lib"]);
    let sub = root.join("lib");
    git(&sub, &["commit", "-q", "--allow-empty", "-m", "next"]);
    let repo = open(root);
    let changes = repo.working_changes().unwrap();
    assert_eq!(
        summary(&changes.unstaged),
        [("lib", ChangeStatus::Modified, 1, 1)]
    );
    let head = git(&sub, &["rev-parse", "HEAD"]);
    let lines = changed_lines(&repo, ChangeArea::Unstaged, "lib");
    assert_eq!(lines[1], format!("+Subproject commit {head}"));
}

#[test]
fn a_file_without_change_has_no_diff() {
    let dir = repo_with(&[("a.txt", "1\n")]);
    write(dir.path(), "a.txt", "2\n");
    let repo = open(dir.path());
    assert!(matches!(
        repo.working_file_diff(ChangeArea::Staged, "a.txt"),
        Err(ReadError::FileUnchanged(path)) if path == "a.txt"
    ));
}

#[test]
fn reading_changes_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    // Same content, newer date: git itself would refresh its index here.
    let file = demo.join("README.md");
    let content = std::fs::read(&file).unwrap();
    std::fs::write(&file, content).unwrap();
    write(&demo, "new.txt", "1\n");
    let before = fingerprint(&demo);
    let repo = open(&demo);
    repo.working_changes().unwrap();
    repo.working_file_diff(ChangeArea::Unstaged, "new.txt")
        .unwrap();
    assert_eq!(fingerprint(&demo), before);
}

/// Paths listed by `git status`, with their area.
fn git_status(root: &Path) -> BTreeSet<(ChangeArea, String)> {
    let mut paths = BTreeSet::new();
    let args = [
        "-c",
        "status.renames=false",
        "status",
        "--porcelain",
        "-uall",
    ];
    for line in git(root, &args).lines() {
        let path = line[3..].trim_matches('"').to_owned();
        if !matches!(&line[..1], " " | "?") {
            paths.insert((ChangeArea::Staged, path.clone()));
        }
        if &line[1..2] != " " {
            paths.insert((ChangeArea::Unstaged, path));
        }
    }
    paths
}

#[test]
fn the_same_files_as_git_status_are_listed() {
    let dir = repo_with(&[
        ("0-first", "1\n"),
        ("chmod.sh", "1\n"),
        ("dir/kept.txt", "1\n"),
        ("dir/gone.txt", "1\n"),
        ("became-dir", "1\n"),
        ("touched.txt", "1\n"),
        ("sub/.gitignore", "*.log\n!keep.log\n"),
    ]);
    let root = dir.path();
    write(root, "0-first", "2\n");
    git(root, &["add", "0-first"]);
    write(root, "touched.txt", "1\n");
    write(root, "sub/a.log", "1\n");
    write(root, "sub/keep.log", "1\n");
    write(root, "sub/é è.txt", "1\n");
    write(root, "intent.txt", "1\n");
    git(root, &["add", "-N", "intent.txt"]);
    git(root, &["rm", "-q", "dir/gone.txt"]);
    std::fs::remove_file(root.join("became-dir")).unwrap();
    write(root, "became-dir/file.txt", "1\n");
    git(root, &["config", "core.quotePath", "false"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(root.join("chmod.sh"), mode).unwrap();
    }
    let changes = open(root).working_changes().unwrap();
    let ours: BTreeSet<_> = [
        (ChangeArea::Staged, &changes.staged),
        (ChangeArea::Unstaged, &changes.unstaged),
    ]
    .into_iter()
    .flat_map(|(area, files)| files.iter().map(move |f| (area, f.path.clone())))
    .collect();
    assert_eq!(ours, git_status(root));
}
