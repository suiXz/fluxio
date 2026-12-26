mod common;

use std::path::Path;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::Git;
use fluxio_git::programs::TerminalEnv;

fn commit(root: &Path, file: &str, text: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", text.trim()]);
}

/// `main` and `other`, which changed the same line of `a.txt`, and `apart`, which did not.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Dana"]);
    git(root, &["config", "user.email", "dana@example.test"]);
    commit(root, "a.txt", "one\n");
    git(root, &["branch", "apart"]);
    git(root, &["switch", "-q", "-c", "other"]);
    commit(root, "a.txt", "theirs\n");
    git(root, &["switch", "-q", "apart"]);
    commit(root, "b.txt", "apart\n");
    git(root, &["switch", "-q", "main"]);
    commit(root, "a.txt", "ours\n");
    dir
}

fn foreseen(root: &Path, from: &str) -> Option<Vec<String>> {
    let tip = |name: &str| CommitId::new(git(root, &["rev-parse", name]));
    let engine = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_path_buf(),
    };
    engine.foresee_merge(&tip("main"), &tip(from))
}

#[test]
fn a_conflict_is_foreseen_with_its_files_and_nothing_is_written() {
    let dir = repo();
    let before = git(dir.path(), &["count-objects"]);
    assert_eq!(
        foreseen(dir.path(), "other"),
        Some(vec!["a.txt".to_owned()])
    );
    assert_eq!(foreseen(dir.path(), "apart"), Some(Vec::new()));
    assert_eq!(git(dir.path(), &["count-objects"]), before);
    assert_eq!(git(dir.path(), &["status", "--porcelain"]), "");
}

#[test]
fn a_git_that_cannot_tell_says_nothing() {
    let dir = repo();
    let engine = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: dir.path().to_path_buf(),
    };
    let main = CommitId::new(git(dir.path(), &["rev-parse", "main"]));
    let missing = CommitId::new("1".repeat(40));
    assert_eq!(engine.foresee_merge(&main, &missing), None);
}
