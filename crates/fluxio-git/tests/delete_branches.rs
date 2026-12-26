mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction};
use fluxio_git::delete_branches::{BranchAt, Place};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::reset::Kept;

/// `one` and `two`, sent to `origin`, and `three`, only here.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "--bare", "origin.git"]);
    let root = dir.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Dana"]);
    git(&root, &["config", "user.email", "dana@example.test"]);
    let origin = dir.path().join("origin.git");
    git(
        &root,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    for branch in ["main", "one", "two", "three"] {
        if branch != "main" {
            git(&root, &["switch", "-q", "-c", branch, "main"]);
        }
        git(&root, &["commit", "-q", "--allow-empty", "-m", branch]);
        if branch != "three" {
            git(&root, &["push", "-q", "-u", "origin", branch]);
        }
    }
    git(&root, &["switch", "-q", "main"]);
    dir
}

fn engine(root: &Path) -> Git {
    Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_path_buf(),
    }
}

fn here(root: &Path, name: &str) -> BranchAt {
    BranchAt {
        name: name.to_owned(),
        at: CommitId::new(git(root, &["rev-parse", name])),
        place: Place::Here { upstream: None },
    }
}

fn there(root: &Path, name: &str) -> BranchAt {
    BranchAt {
        place: Place::There {
            remote: "origin".to_owned(),
        },
        ..here(root, name)
    }
}

fn delete(root: &Path, branches: Vec<BranchAt>) -> Kept {
    let action = GitAction::DeleteBranches { branches };
    let never = AtomicBool::new(false);
    engine(root).run_keeping(&action, &never).unwrap()
}

fn branches(root: &Path) -> String {
    let format = "--format=%(refname:short) %(upstream:short)";
    let list = git(
        root,
        &["for-each-ref", format, "refs/heads", "refs/remotes"],
    );
    let mut lines: Vec<&str> = list.lines().map(str::trim).collect();
    lines.sort_unstable();
    lines.join("|")
}

#[test]
fn branches_go_together_and_come_back_with_what_they_followed() {
    let dir = repo();
    let root = dir.path().join("repo");
    let before = branches(&root);
    let chosen = vec![
        there(&root, "one"),
        here(&root, "one"),
        here(&root, "two"),
        here(&root, "three"),
    ];
    let kept = delete(&root, chosen);
    assert!(kept.not_deleted.is_empty());
    assert_eq!(branches(&root), "main origin/main|origin/main|origin/two");
    let back = GitAction::RestoreBranches {
        branches: kept.gone,
    };
    engine(&root).run(&back).unwrap();
    assert_eq!(branches(&root), before);
    // Tried again after a failure: those that are back already stay as they are.
    engine(&root).run(&back).unwrap();
}

#[test]
fn a_branch_that_cannot_go_leaves_the_others_go() {
    let dir = repo();
    let root = dir.path().join("repo");
    let mut moved = here(&root, "two");
    moved.at = here(&root, "main").at;
    let mut gone_on = there(&root, "one");
    gone_on.at = here(&root, "main").at;
    let chosen = vec![gone_on, here(&root, "one"), moved, here(&root, "three")];
    let kept = delete(&root, chosen);
    let names = |branches: &[BranchAt]| branches.iter().map(BranchAt::shown).collect::<Vec<_>>();
    assert_eq!(names(&kept.gone), ["three"]);
    let stay: Vec<BranchAt> = kept.not_deleted.into_iter().map(|one| one.branch).collect();
    // The one of its remote moved: the branch stays here too.
    assert_eq!(names(&stay), ["origin/one", "two"]);
    assert_eq!(
        branches(&root),
        "main origin/main|one origin/one|origin/main|origin/one|origin/two|two origin/two"
    );
}
