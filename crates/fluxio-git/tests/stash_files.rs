//! Putting a few files aside.

mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// A repository with one commit of `a.txt`, `b.txt` and `old.txt`, where logs are ignored.
fn repository() -> (tempfile::TempDir, PathBuf, Git) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    let settings = [
        ("user.name", "Dana"),
        ("user.email", "dana@example.test"),
        ("commit.gpgSign", "false"),
        ("core.autocrlf", "false"),
    ];
    for (name, value) in settings {
        git(&root, &["config", name, value]);
    }
    write(&root, "a.txt", "a\n");
    write(&root, "b.txt", "b\n");
    write(&root, "old.txt", "one\ntwo\nthree\n");
    write(&root, ".gitignore", "*.log\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "first"]);
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.clone(),
    };
    (dir, root, user)
}

fn stash(message: &str, paths: &[&str]) -> GitAction {
    GitAction::StashPush {
        message: message.into(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    }
}

fn status(root: &Path) -> Vec<String> {
    let status = git(root, &["status", "--porcelain", "-uall", "--no-renames"]);
    status.lines().map(str::to_owned).collect()
}

fn stashes(root: &Path) -> Vec<String> {
    let list = git(root, &["stash", "list", "--format=%s"]);
    list.lines().map(str::to_owned).collect()
}

fn pop(root: &Path, user: &Git) {
    let stash = CommitId::new(git(root, &["rev-parse", "stash@{0}"]));
    user.run(&GitAction::StashPop { stash }).unwrap();
}

/// Nothing of the index made for the stash is left behind.
fn assert_tidy(root: &Path) {
    let files = std::fs::read_dir(root.join(".git")).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let left: Vec<_> = names.filter(|name| name.contains("fluxio")).collect();
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn only_the_given_files_go_and_the_staged_ones_stay_staged() {
    let (_dir, root, user) = repository();
    write(&root, "a.txt", "mine\n");
    write(&root, "new/n.txt", "new\n");
    write(&root, "new/other.txt", "other\n");
    write(&root, "b.txt", "staged\n");
    git(&root, &["add", "b.txt"]);
    user.run(&stash("--two files", &["a.txt", "new/n.txt"]))
        .unwrap();
    assert_eq!(status(&root), ["M  b.txt", "?? new/other.txt"]);
    assert_eq!(stashes(&root), ["On main: --two files"]);
    assert_eq!(read(&root, "a.txt"), "a\n");
    assert_tidy(&root);

    // The file that stayed changes again and is committed: the stash knows nothing of it.
    write(&root, "b.txt", "staged\nand more\n");
    git(&root, &["commit", "-q", "-am", "second"]);
    pop(&root, &user);
    assert_eq!(
        status(&root),
        [" M a.txt", "?? new/n.txt", "?? new/other.txt"]
    );
    assert_eq!(read(&root, "a.txt"), "mine\n");
}

#[test]
fn a_renamed_file_goes_with_both_names() {
    let (_dir, root, user) = repository();
    git(&root, &["mv", "old.txt", "renamed.txt"]);
    user.run(&stash("", &["renamed.txt", "old.txt"])).unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    assert!(root.join("old.txt").exists());
    pop(&root, &user);
    assert!(!root.join("old.txt").exists());
    assert_eq!(read(&root, "renamed.txt"), "one\ntwo\nthree\n");
}

#[test]
fn a_file_staged_in_part_goes_whole() {
    let (_dir, root, user) = repository();
    write(&root, "a.txt", "staged\n");
    git(&root, &["add", "a.txt"]);
    write(&root, "a.txt", "staged\nthen more\n");
    user.run(&stash("", &["a.txt"])).unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    pop(&root, &user);
    assert_eq!(read(&root, "a.txt"), "staged\nthen more\n");
}

#[test]
fn deleted_added_and_ignored_files_go_too() {
    let (_dir, root, user) = repository();
    git(&root, &["rm", "-q", "a.txt"]);
    write(&root, "added.txt", "added\n");
    write(&root, "kept.log", "log\n");
    write(&root, "other.log", "log\n");
    git(&root, &["add", "-f", "added.txt", "kept.log"]);
    user.run(&stash("", &["a.txt", "added.txt", "kept.log"]))
        .unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    assert!(!root.join("kept.log").exists());
    assert!(root.join("other.log").exists(), "nobody asked for this one");
    pop(&root, &user);
    assert!(!root.join("a.txt").exists());
    assert_eq!(read(&root, "added.txt"), "added\n");
    assert_eq!(read(&root, "kept.log"), "log\n");
}

#[test]
fn names_are_taken_literally() {
    let (_dir, root, user) = repository();
    write(&root, "[ab].txt", "mine\n");
    write(&root, "a.txt", "mine\n");
    user.run(&stash("", &["[ab].txt"])).unwrap();
    assert_eq!(status(&root), [" M a.txt"]);
}

#[test]
fn a_file_added_without_its_content_does_not_block_the_others() {
    let (_dir, root, user) = repository();
    write(&root, "a.txt", "mine\n");
    write(&root, "z.txt", "z\n");
    git(&root, &["add", "--intent-to-add", "z.txt"]);
    user.run(&stash("", &["a.txt"])).unwrap();
    assert_eq!(status(&root), [" A z.txt"]);
}

#[test]
fn changes_only_the_index_has_are_never_lost() {
    let (_dir, root, user) = repository();
    write(&root, "a.txt", "staged\n");
    git(&root, &["add", "a.txt"]);
    write(&root, "a.txt", "a\n");
    write(&root, "gone.txt", "staged\n");
    git(&root, &["add", "gone.txt"]);
    std::fs::remove_file(root.join("gone.txt")).unwrap();
    write(&root, "b.txt", "mine\n");
    let before = status(&root);
    let refused = user.run(&stash("", &["a.txt", "b.txt", "gone.txt"]));
    let files = vec!["a.txt".to_owned(), "gone.txt".to_owned()];
    assert_eq!(
        refused.unwrap_err().problem,
        Some(GitProblem::CannotStash(files))
    );
    assert_eq!(status(&root), before);
    assert_eq!(stashes(&root), Vec::<String>::new());
    assert_tidy(&root);
}

#[test]
fn a_file_in_conflict_stays_and_the_others_can_go() {
    let (_dir, root, user) = repository();
    git(&root, &["switch", "-q", "-c", "other"]);
    write(&root, "a.txt", "theirs\n");
    git(&root, &["commit", "-q", "-am", "theirs"]);
    git(&root, &["switch", "-q", "main"]);
    write(&root, "a.txt", "ours\n");
    git(&root, &["commit", "-q", "-am", "ours"]);
    let merge = std::process::Command::new("git")
        .current_dir(&root)
        .args(["merge", "-q", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    write(&root, "b.txt", "mine\n");
    let refused = user.run(&stash("", &["a.txt"])).unwrap_err();
    let files = vec!["a.txt".to_owned()];
    assert_eq!(refused.problem, Some(GitProblem::CannotStash(files)));
    user.run(&stash("", &["b.txt"])).unwrap();
    assert_eq!(status(&root), ["UU a.txt"]);
}

#[test]
fn files_without_changes_make_no_stash() {
    let (_dir, root, user) = repository();
    write(&root, "b.txt", "mine\n");
    let refused = user.run(&stash("", &["a.txt"])).unwrap_err();
    assert_eq!(refused.problem, Some(GitProblem::NothingToStash));
    assert_eq!(stashes(&root), Vec::<String>::new());
    assert_eq!(status(&root), [" M b.txt"]);
}

#[test]
fn an_index_left_by_a_crash_is_replaced() {
    let (_dir, root, user) = repository();
    write(&root, ".git/fluxio-stash-index", "not an index");
    write(&root, "a.txt", "mine\n");
    user.run(&stash("", &["a.txt"])).unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    assert_tidy(&root);
}

#[test]
fn a_file_changed_by_a_filter_comes_back_as_it_was() {
    let (_dir, root, user) = repository();
    write(&root, ".gitattributes", "*.up filter=case\n");
    git(&root, &["config", "filter.case.clean", "tr A-Z a-z"]);
    git(&root, &["config", "filter.case.smudge", "tr a-z A-Z"]);
    write(&root, "t.up", "TEXT\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "second"]);
    write(&root, "t.up", "OTHER\n");
    user.run(&stash("", &["t.up"])).unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    assert_eq!(read(&root, "t.up"), "TEXT\n");
    pop(&root, &user);
    assert_eq!(status(&root), [" M t.up"]);
    assert_eq!(read(&root, "t.up"), "OTHER\n");
}

#[test]
fn files_left_out_of_a_sparse_checkout_stay_out() {
    let (_dir, root, user) = repository();
    write(&root, "far/f.txt", "far\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "second"]);
    git(&root, &["sparse-checkout", "set", "--cone", "near"]);
    assert!(!root.join("far/f.txt").exists());
    write(&root, "a.txt", "mine\n");
    user.run(&stash("", &["a.txt"])).unwrap();
    assert_eq!(status(&root), Vec::<String>::new());
    assert!(!root.join("far/f.txt").exists());
    pop(&root, &user);
    assert_eq!(status(&root), [" M a.txt"]);
}

#[test]
fn another_worktree_has_its_own_index() {
    let (_dir, root, user) = repository();
    git(&root, &["worktree", "add", "-q", "-b", "side", "../side"]);
    let side = root.parent().unwrap().join("side");
    write(&side, "a.txt", "mine\n");
    write(&side, "b.txt", "staged\n");
    git(&side, &["add", "b.txt"]);
    let user = Git {
        root: side.clone(),
        ..user
    };
    user.run(&stash("", &["a.txt"])).unwrap();
    assert_eq!(status(&side), ["M  b.txt"]);
}
