//! Renaming stashes, and reading their new files.

mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{ChangeStatus, CommitId, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

/// A repository with three stashes: "two", one without name, and "zero", from the newest.
fn open() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "first"]);
    for (text, name) in [("0", Some("zero")), ("1", None), ("2", Some("two"))] {
        std::fs::write(dir.path().join("a.txt"), text).unwrap();
        std::fs::write(dir.path().join(format!("new-{text}.txt")), text).unwrap();
        let mut args = vec!["stash", "push", "-q", "--include-untracked"];
        args.extend(name.iter().flat_map(|name| ["-m", *name]));
        git(dir.path(), &args);
    }
    dir
}

fn list(repo: &Path, format: &str) -> Vec<String> {
    let format = format!("--format={format}");
    let list = git(repo, &["stash", "list", &format]);
    list.lines().map(str::to_owned).collect()
}

fn rename(repo: &Path, stash: &str, name: &str) -> Result<Option<CommitId>, Option<GitProblem>> {
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: repo.to_path_buf(),
    };
    let action = GitAction::RenameStash {
        stash: CommitId::new(stash),
        name: name.into(),
    };
    let kept = user.run_keeping(&action, &AtomicBool::new(false));
    kept.map(|kept| kept.renamed).map_err(|err| err.problem)
}

#[test]
fn a_stash_keeps_its_place_and_its_content_under_another_name() {
    for place in 0..3 {
        let dir = open();
        let (before, names) = (
            list(dir.path(), "%H %T %P %at %ct %an"),
            list(dir.path(), "%gs"),
        );
        let ids = list(dir.path(), "%H");
        let renamed = rename(dir.path(), &ids[place], "a: \"new\" é").unwrap();
        let mut expected = names.clone();
        expected[place] = "On main: a: \"new\" é".into();
        assert_eq!(list(dir.path(), "%gs"), expected);
        assert_eq!(list(dir.path(), "%s"), expected);
        assert_eq!(list(dir.path(), "%H")[place], renamed.unwrap().as_str());
        let after = list(dir.path(), "%H %T %P %at %ct %an");
        for (i, (before, after)) in before.iter().zip(&after).enumerate() {
            let same = before[41..] == after[41..] && (before == after || i == place);
            assert!(same, "{before} became {after}");
        }
        git(
            dir.path(),
            &["stash", "pop", "-q", &format!("stash@{{{place}}}")],
        );
        let new = dir.path().join(format!("new-{}.txt", 2 - place));
        assert!(new.exists());
    }
}

#[test]
fn the_same_name_changes_nothing() {
    let dir = open();
    let before = list(dir.path(), "%H %gs %gd");
    let ids = list(dir.path(), "%H");
    rename(dir.path(), &ids[2], "zero").unwrap();
    assert_eq!(list(dir.path(), "%H %gs %gd"), before);
}

#[test]
fn a_stash_that_is_gone_is_not_renamed() {
    let dir = open();
    let ids = list(dir.path(), "%H");
    git(dir.path(), &["stash", "drop", "-q"]);
    let gone = rename(dir.path(), &ids[0], "other");
    assert_eq!(gone, Err(Some(GitProblem::StashGone)));
    assert_eq!(list(dir.path(), "%H"), ids[1..]);
}

#[test]
fn the_details_of_a_stash_tell_its_new_files() {
    let dir = open();
    let id = CommitId::new(&list(dir.path(), "%H")[0]);
    let reader = GixRepository::open(dir.path()).unwrap();
    let details = reader.commit_details(&id).unwrap();
    let files: Vec<_> = details
        .changes
        .iter()
        .map(|change| (change.path.as_str(), change.status))
        .collect();
    let expected = [
        ("a.txt", ChangeStatus::Modified),
        ("new-2.txt", ChangeStatus::Added),
    ];
    assert_eq!(files, expected);
    let diff = reader.file_diff(&id, "new-2.txt").unwrap();
    assert_eq!(diff.hunks[0].lines[0].content, "2");
}

#[test]
fn a_merge_of_three_branches_is_not_read_as_a_stash() {
    let dir = open();
    for branch in ["b", "c"] {
        git(dir.path(), &["switch", "-q", "-c", branch, "main"]);
        std::fs::write(dir.path().join(branch), "x\n").unwrap();
        git(dir.path(), &["add", "-A"]);
        git(dir.path(), &["commit", "-q", "-m", branch]);
    }
    git(dir.path(), &["switch", "-q", "main"]);
    // Otherwise main would only move forward, and the merge would have two parents.
    git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "main"]);
    git(dir.path(), &["merge", "-q", "--no-edit", "b", "c"]);
    let id = CommitId::new(git(dir.path(), &["rev-parse", "HEAD"]).trim());
    let reader = GixRepository::open(dir.path()).unwrap();
    let changes = reader.commit_details(&id).unwrap().changes;
    assert_eq!(changes.len(), 2);
}
