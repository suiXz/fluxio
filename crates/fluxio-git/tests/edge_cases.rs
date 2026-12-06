mod common;

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

use common::{git, make_demo};
use fluxio_core::{CommitId, Head, RefKind, RepositoryReader, layout, order_commits};
use fluxio_git::{GixRepository, OpenError};

#[test]
fn empty_repository_has_unborn_head_and_no_commits() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let repo = GixRepository::open(dir.path()).unwrap();
    assert_eq!(
        repo.head().unwrap(),
        Head::Unborn {
            name: "main".into()
        }
    );
    assert!(repo.refs().unwrap().is_empty());
    assert!(repo.commits().unwrap().is_empty());
}

#[test]
fn detached_head_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["checkout", "-q", "--detach", "HEAD~1"]);
    let target = CommitId::new(git(&demo, &["rev-parse", "HEAD"]));
    let repo = GixRepository::open(&demo).unwrap();
    assert_eq!(repo.head().unwrap(), Head::Detached { target });
}

#[test]
fn shallow_clone_is_readable() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let clone = dir.path().join("shallow");
    let url = format!("file://{}", demo.display());
    git(
        dir.path(),
        &["clone", "-q", "--depth", "2", &url, clone.to_str().unwrap()],
    );
    let repo = GixRepository::open(&clone).unwrap();
    let commits = repo.commits().unwrap();
    assert_eq!(commits.len(), 2);
    let ordered = order_commits(commits);
    assert_eq!(layout(&ordered, repo.head().unwrap().target()).len(), 2);
}

#[test]
fn non_utf8_message_is_read() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let status = Command::new("git")
        .current_dir(dir.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .args([
            "-c",
            "i18n.commitEncoding=ISO-8859-1",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
        ])
        .arg(OsStr::from_bytes(b"caf\xe9"))
        .status()
        .unwrap();
    assert!(status.success());
    let commits = GixRepository::open(dir.path()).unwrap().commits().unwrap();
    assert!(commits[0].summary.starts_with("caf"));
    assert_eq!(commits[0].summary.chars().count(), 4);
}

#[test]
fn opens_from_a_subdirectory_with_spaces_in_path() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(&dir.path().join("with spaces"));
    let repo = GixRepository::open(&demo.join("src")).unwrap();
    assert!(matches!(repo.head().unwrap(), Head::Branch { name, .. } if name == "main"));
}

#[test]
fn opening_a_plain_directory_fails() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        GixRepository::open(dir.path()),
        Err(OpenError::NotARepository(_))
    ));
}

#[test]
fn linked_worktree_sees_shared_refs() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let worktree = dir.path().join("wt");
    git(
        &demo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt-branch",
            worktree.to_str().unwrap(),
        ],
    );
    let repo = GixRepository::open(&worktree).unwrap();
    assert!(matches!(repo.head().unwrap(), Head::Branch { name, .. } if name == "wt-branch"));
    assert!(
        repo.refs()
            .unwrap()
            .iter()
            .any(|r| r.name == "main" && r.kind == RefKind::LocalBranch)
    );
    assert_eq!(
        repo.common_dir().canonicalize().unwrap(),
        demo.join(".git").canonicalize().unwrap()
    );
    assert_ne!(repo.git_dir(), repo.common_dir());
}

#[test]
fn commit_touching_a_submodule_is_readable() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    let main = dir.path().join("main");
    for repo in [&lib, &main] {
        std::fs::create_dir(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        git(repo, &["commit", "-q", "--allow-empty", "-m", "root"]);
    }
    git(
        &main,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            lib.to_str().unwrap(),
            "vendor/lib",
        ],
    );
    git(&main, &["commit", "-q", "-m", "add submodule"]);
    let repo = GixRepository::open(&main).unwrap();
    let id = common::by_summary(&repo.commits().unwrap(), "add submodule")
        .id
        .clone();
    let details = repo.commit_details(&id).unwrap();
    assert!(
        details
            .changes
            .iter()
            .any(|c| c.path == "vendor/lib" && c.status == fluxio_core::ChangeStatus::Added)
    );
    assert!(repo.file_diff(&id, "vendor/lib").is_ok());
}

#[test]
fn broken_ref_file_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    std::fs::write(demo.join(".git/refs/heads/broken"), "").unwrap();
    let repo = GixRepository::open(&demo).unwrap();
    let refs = repo.refs().unwrap();
    assert!(refs.iter().any(|r| r.name == "main"));
    assert!(!refs.iter().any(|r| r.name == "broken"));
    assert!(!repo.commits().unwrap().is_empty());
}

#[test]
fn shallow_boundary_commit_has_details() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let clone = dir.path().join("shallow");
    let url = format!("file://{}", demo.display());
    git(
        dir.path(),
        &["clone", "-q", "--depth", "2", &url, clone.to_str().unwrap()],
    );
    let repo = GixRepository::open(&clone).unwrap();
    let boundary = common::by_summary(&repo.commits().unwrap(), "Merge topics a, b and c")
        .id
        .clone();
    let details = repo.commit_details(&boundary).unwrap();
    assert!(!details.changes.is_empty());
}

#[test]
fn paths_are_absolute_when_opened_with_a_relative_path() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(&demo).unwrap();
    let repo = GixRepository::open(std::path::Path::new("."));
    std::env::set_current_dir(previous).unwrap();
    let repo = repo.unwrap();
    assert!(repo.git_dir().is_absolute(), "{:?}", repo.git_dir());
    assert!(repo.common_dir().is_absolute(), "{:?}", repo.common_dir());
}

#[test]
fn non_utf8_author_name_is_read() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let status = Command::new("git")
        .current_dir(dir.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", OsStr::from_bytes(b"Ren\xe9"))
        .env("GIT_AUTHOR_EMAIL", "rene@example.test")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.test")
        .args(["commit", "-q", "--allow-empty", "-m", "latin1 author"])
        .status()
        .unwrap();
    assert!(status.success());
    let commits = GixRepository::open(dir.path()).unwrap().commits().unwrap();
    assert!(commits[0].author.name.starts_with("Ren"));
    assert_eq!(commits[0].author.name.chars().count(), 4);
}
