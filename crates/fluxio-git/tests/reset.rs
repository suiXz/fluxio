mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::{Git, GitAction, GitProblem};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::reset::ResetMode;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    user: Git,
}

/// A repository on `main` with two commits: `a.txt`, then `b.txt`.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.test"]);
    write_commit(&root, "a.txt", "one\ntwo\nthree\nfour\nfive\n", "First");
    write_commit(&root, "b.txt", "b\n", "Second");
    let user = Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.clone(),
    };
    Fixture {
        _dir: dir,
        root,
        user,
    }
}

fn write_commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-q", "-m", message]);
}

impl Fixture {
    fn id(&self, rev: &str) -> CommitId {
        CommitId::new(git(&self.root, &["rev-parse", rev]))
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }

    fn status(&self) -> Vec<String> {
        let status = git(&self.root, &["status", "--porcelain", "-uall"]);
        status.lines().map(str::to_owned).collect()
    }

    /// What is staged, and what is not: tells a file staged by halves.
    fn changes(&self) -> [String; 2] {
        [&["diff", "--cached"][..], &["diff"]].map(|args| git(&self.root, args))
    }

    /// `a.txt` changed, with only its first change staged.
    fn stage_by_halves(&self) {
        self.write("a.txt", "ONE\ntwo\nthree\nfour\nfive\n");
        git(&self.root, &["add", "a.txt"]);
        self.write("a.txt", "ONE\ntwo\nthree\nfour\nFIVE\n");
    }
}

fn move_head(from: Option<CommitId>, to: Option<CommitId>) -> GitAction {
    GitAction::MoveHead {
        branch: "main".into(),
        from,
        to,
    }
}

#[test]
fn taking_a_commit_back_gives_the_index_it_was_made_from() {
    let fixture = fixture();
    let before = fixture.id("HEAD");
    fixture.stage_by_halves();
    let changes = fixture.changes();
    let message = "Half".to_owned();
    fixture.user.run(&GitAction::Commit { message }).unwrap();
    let back = move_head(Some(fixture.id("HEAD")), Some(before.clone()));
    fixture.user.run(&back).unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.changes(), changes);
}

#[test]
fn taking_an_amend_back_gives_the_first_commit_and_the_staged_files() {
    let fixture = fixture();
    let before = fixture.id("HEAD");
    fixture.stage_by_halves();
    let changes = fixture.changes();
    let action = GitAction::Amend {
        message: "Second, better".into(),
        head: before.clone(),
    };
    fixture.user.run(&action).unwrap();
    let back = move_head(Some(fixture.id("HEAD")), Some(before.clone()));
    fixture.user.run(&back).unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.changes(), changes);
}

#[test]
fn the_first_commit_is_taken_back_and_put_again() {
    let fixture = fixture();
    git(&fixture.root, &["reset", "-q", "--hard", "HEAD~1"]);
    let first = fixture.id("HEAD");
    fixture
        .user
        .run(&move_head(Some(first.clone()), None))
        .unwrap();
    assert_eq!(fixture.status(), ["A  a.txt"]);
    let again = move_head(None, Some(first.clone()));
    fixture.user.run(&again).unwrap();
    assert_eq!(fixture.id("main"), first);
    assert!(fixture.status().is_empty());
    let error = fixture.user.run(&again).unwrap_err();
    assert_eq!(error.problem, Some(GitProblem::HeadMoved));
}

#[test]
fn a_commit_is_not_taken_back_once_the_branch_has_moved() {
    let fixture = fixture();
    let (first, second) = (fixture.id("HEAD~1"), fixture.id("HEAD"));
    let error = fixture.user.run(&move_head(Some(first.clone()), None));
    assert_eq!(error.unwrap_err().problem, Some(GitProblem::HeadMoved));
    git(&fixture.root, &["switch", "-q", "-c", "other"]);
    let error = fixture
        .user
        .run(&move_head(Some(second.clone()), Some(first)));
    assert_eq!(error.unwrap_err().problem, Some(GitProblem::HeadMoved));
    assert_eq!(fixture.id("HEAD"), second);
}

fn reset_to(fixture: &Fixture, to: &str, mode: ResetMode) -> GitAction {
    GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id("HEAD"),
        to: fixture.id(to),
        mode,
        replaced: Vec::new(),
    }
}

/// Runs a reset, then gives the action that undoes it.
fn reset(fixture: &Fixture, to: &str, mode: ResetMode) -> GitAction {
    let (before, target) = (fixture.id("HEAD"), fixture.id(to));
    let action = reset_to(fixture, to, mode);
    let kept = fixture.user.run_keeping(&action, &AtomicBool::new(false));
    let kept = kept.unwrap();
    assert!(kept.undoes(mode));
    assert_eq!(fixture.id("main"), target);
    GitAction::UndoReset {
        branch: "main".into(),
        from: fixture.id("HEAD"),
        to: before,
        mode,
        kept: Box::new(kept),
    }
}

#[test]
fn a_reset_keeps_the_changes_staged_or_not_or_takes_them_out() {
    for (mode, status) in [
        (ResetMode::Soft, &["A  b.txt"][..]),
        (ResetMode::Mixed, &["?? b.txt"]),
        (ResetMode::Keep, &[]),
        (ResetMode::Hard, &[]),
    ] {
        let fixture = fixture();
        let before = fixture.id("HEAD");
        let undo = reset(&fixture, "HEAD~1", mode);
        assert_eq!(fixture.status(), status, "{mode:?}");
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.id("main"), before);
        assert!(fixture.status().is_empty(), "{mode:?}");
        assert!(fixture.root.join("b.txt").exists());
    }
}

#[test]
fn undoing_a_reset_gives_back_a_file_staged_by_halves() {
    for mode in ResetMode::ALL {
        let fixture = fixture();
        fixture.stage_by_halves();
        let changes = fixture.changes();
        let undo = reset(&fixture, "HEAD~1", mode);
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.changes(), changes, "{mode:?}");
    }
}

#[test]
fn undoing_a_reset_never_loses_a_file_staged_since() {
    let fixture = fixture();
    let undo = reset(&fixture, "HEAD~1", ResetMode::Mixed);
    let after = fixture.id("HEAD");
    fixture.write("a.txt", "staged since\n");
    git(&fixture.root, &["add", "a.txt"]);
    let error = fixture.user.run(&undo).unwrap_err();
    assert_eq!(error.problem, Some(GitProblem::IndexChanged));
    assert_eq!(fixture.id("HEAD"), after);
    assert_eq!(fixture.status(), ["M  a.txt", "?? b.txt"]);
}

#[test]
fn a_reset_that_would_lose_a_change_is_refused_by_git() {
    let fixture = fixture();
    fixture.write("b.txt", "changed\n");
    let action = reset_to(&fixture, "HEAD~1", ResetMode::Keep);
    let before = fixture.id("HEAD");
    let error = fixture.user.run_keeping(&action, &AtomicBool::new(false));
    assert!(error.is_err());
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.status(), [" M b.txt"]);
}

#[test]
fn a_reset_works_with_a_split_or_a_sparse_index() {
    for setup in [
        &["update-index", "--split-index"][..],
        &["sparse-checkout", "set", "--cone", "--sparse-index"],
    ] {
        let fixture = fixture();
        git(&fixture.root, setup);
        fixture.stage_by_halves();
        let changes = fixture.changes();
        let undo = reset(&fixture, "HEAD~1", ResetMode::Mixed);
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.changes(), changes, "{setup:?}");
    }
}

fn hard(fixture: &Fixture, to: &str, replaced: &[&str]) -> GitAction {
    let mut action = reset_to(fixture, to, ResetMode::Hard);
    if let GitAction::ResetBranch {
        replaced: shown, ..
    } = &mut action
    {
        *shown = replaced.iter().map(|file| file.to_string()).collect();
    }
    action
}

fn problem(fixture: &Fixture, action: &GitAction) -> Option<GitProblem> {
    let result = fixture.user.run_keeping(action, &AtomicBool::new(false));
    result.unwrap_err().problem
}

#[test]
fn a_hard_reset_erases_every_change_and_its_undo_brings_all_back() {
    let fixture = fixture();
    let root = &fixture.root;
    write_commit(root, "c.txt", "c\n", "Third");
    write_commit(root, "d.txt", "d\n", "Fourth");
    fixture.stage_by_halves();
    fixture.write("added.txt", "added\n");
    git(root, &["add", "added.txt"]);
    git(root, &["rm", "-q", "c.txt"]);
    git(root, &["mv", "d.txt", "moved.txt"]);
    fixture.write("new.txt", "new\n");
    let (status, changes) = (fixture.status(), fixture.changes());
    for to in ["HEAD", "HEAD~3"] {
        let undo = reset(&fixture, to, ResetMode::Hard);
        assert_eq!(fixture.status(), ["?? new.txt"], "{to}");
        fixture.user.run(&undo).unwrap();
        assert_eq!(fixture.status(), status, "{to}");
        assert_eq!(fixture.changes(), changes, "{to}");
        assert_eq!(git(root, &["stash", "list"]), "");
    }
}

#[test]
fn files_replaced_for_good_are_named_before_a_hard_reset() {
    let fixture = fixture();
    let root = &fixture.root;
    fixture.write(".env", "from the commit\n");
    fixture.write("plain", "a file\n");
    std::fs::create_dir(root.join("folder")).unwrap();
    fixture.write("folder/x", "x\n");
    fixture.write("free.txt", "free\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "More"]);
    let target = fixture.id("HEAD");
    git(root, &["branch", "more"]);
    git(root, &["reset", "-q", "--hard", "HEAD~1"]);
    fixture.write(".git/info/exclude", ".env\n");
    fixture.write(".env", "secret\n");
    std::fs::create_dir(root.join("plain")).unwrap();
    fixture.write("plain/deep", "deep\n");
    fixture.write("folder", "a file\n");
    fixture.write("mine.txt", "mine\n");
    let files = [".env", "folder", "plain/deep"];
    assert_eq!(fixture.user.replaced_by(&target).unwrap(), files);
    let refused = problem(&fixture, &hard(&fixture, "more", &files[1..]));
    let all = files.map(str::to_owned).to_vec();
    assert_eq!(refused, Some(GitProblem::FilesInTheWay(all)));
    assert_eq!(
        std::fs::read_to_string(root.join(".env")).unwrap(),
        "secret\n"
    );
    let action = hard(&fixture, "more", &files);
    let never = AtomicBool::new(false);
    fixture.user.run_keeping(&action, &never).unwrap();
    assert_eq!(fixture.id("main"), target);
    assert_eq!(fixture.status(), ["?? mine.txt"]);
}

#[test]
fn a_hard_reset_to_what_is_not_an_id_never_reaches_git() {
    let fixture = fixture();
    // As an option, it would have git write over that file.
    let to = CommitId::new("--output=a.txt");
    let refused = Some(GitProblem::InvalidName(to.to_string()));
    let named = fixture.user.replaced_by(&to);
    assert_eq!(
        named.map_err(|failure| failure.problem),
        Err(refused.clone())
    );
    let action = GitAction::ResetBranch {
        branch: "main".into(),
        from: fixture.id("HEAD"),
        to,
        mode: ResetMode::Hard,
        replaced: Vec::new(),
    };
    assert_eq!(problem(&fixture, &action), refused);
    assert_eq!(fixture.status(), Vec::<String>::new());
}

#[test]
fn a_hard_reset_without_undo_is_refused() {
    let fixture = fixture();
    fixture.write("a.txt", "changed\n");
    fixture.write("later.txt", "later\n");
    git(&fixture.root, &["add", "--intent-to-add", "later.txt"]);
    let status = fixture.status();
    let refused = problem(&fixture, &hard(&fixture, "HEAD~1", &[]));
    let files = vec!["later.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::IntentToAdd(files)));
    assert_eq!(fixture.status(), status);
}

#[test]
fn undoing_a_hard_reset_is_all_or_nothing() {
    let fixture = fixture();
    fixture.write("a.txt", "erased\n");
    fixture.write("added.txt", "added\n");
    git(&fixture.root, &["add", "added.txt"]);
    let before = fixture.id("HEAD");
    let undo = reset(&fixture, "HEAD~1", ResetMode::Hard);
    let after = fixture.id("HEAD");
    fixture.write("a.txt", "written since\n");
    let refused = fixture.user.run(&undo).unwrap_err().problem;
    let files = vec!["a.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::ChangedSince(files)));
    assert_eq!(fixture.id("HEAD"), after);
    assert_eq!(fixture.status(), [" M a.txt"]);
    git(&fixture.root, &["checkout", "-q", "a.txt"]);
    // Git writes over an ignored file without a word.
    fixture.write(".git/info/exclude", "added.txt\n");
    fixture.write("added.txt", "written since\n");
    let refused = fixture.user.run(&undo).unwrap_err().problem;
    let files = vec!["added.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::ChangedSince(files)));
    assert_eq!(fixture.id("HEAD"), after);
    std::fs::remove_file(fixture.root.join("added.txt")).unwrap();
    fixture.user.run(&undo).unwrap();
    assert_eq!(fixture.id("HEAD"), before);
    assert_eq!(fixture.status(), [" M a.txt", "A  added.txt"]);
}

#[test]
fn the_work_inside_a_submodule_outlives_a_hard_reset() {
    let fixture = fixture();
    let root = &fixture.root;
    let library = root.parent().unwrap().join("library");
    std::fs::create_dir(&library).unwrap();
    git(&library, &["init", "-q", "-b", "main"]);
    write_commit(&library, "lib.txt", "1\n", "One");
    let address = library.to_str().unwrap();
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "-q"];
    git(root, &[&add[..], &[address, "lib"]].concat());
    git(root, &["commit", "-q", "-m", "Library"]);
    git(root, &["config", "submodule.recurse", "true"]);
    fixture.write("lib/lib.txt", "work\n");
    write_commit(&root.join("lib"), "more.txt", "more\n", "In the library");
    fixture.write("lib/lib.txt", "more work\n");
    fixture.write("a.txt", "changed\n");
    let status = fixture.status();
    let undo = reset(&fixture, "HEAD", ResetMode::Hard);
    assert_eq!(fixture.status(), [" M lib"]);
    let work = std::fs::read_to_string(root.join("lib/lib.txt")).unwrap();
    assert_eq!(work, "more work\n");
    fixture.user.run(&undo).unwrap();
    assert_eq!(fixture.status(), status);
}

#[test]
fn a_file_only_taken_out_of_the_index_comes_back_as_it_was() {
    let fixture = fixture();
    git(&fixture.root, &["rm", "-q", "--cached", "b.txt"]);
    fixture.write("b.txt", "mine\n");
    let status = fixture.status();
    let undo = reset(&fixture, "HEAD", ResetMode::Hard);
    assert!(fixture.status().is_empty());
    fixture.user.run(&undo).unwrap();
    assert_eq!(fixture.status(), status);
    // Git leaves it there when the target does not have it: it is then in the way.
    let undo = reset(&fixture, "HEAD~1", ResetMode::Hard);
    assert_eq!(fixture.status(), ["?? b.txt"]);
    let refused = fixture.user.run(&undo).unwrap_err().problem;
    let files = vec!["b.txt".to_owned()];
    assert_eq!(refused, Some(GitProblem::ChangedSince(files)));
    std::fs::remove_file(fixture.root.join("b.txt")).unwrap();
    fixture.user.run(&undo).unwrap();
    assert_eq!(fixture.status(), status);
    let left = std::fs::read_to_string(fixture.root.join("b.txt")).unwrap();
    assert_eq!(left, "mine\n");
}

#[test]
fn a_deleted_branch_comes_back_with_what_it_followed() {
    let fixture = fixture();
    let root = &fixture.root;
    git(root, &["branch", "side"]);
    git(root, &["config", "branch.side.remote", "origin"]);
    git(root, &["config", "branch.side.merge", "refs/heads/gone"]);
    let at = fixture.id("side");
    let never = AtomicBool::new(false);
    let delete = GitAction::Delete {
        branch: "side".into(),
        at: at.clone(),
    };
    let kept = fixture.user.run_keeping(&delete, &never).unwrap();
    assert_eq!(git(root, &["branch", "--list", "side"]), "");
    let restore = GitAction::RestoreBranch {
        branch: "side".into(),
        at: at.clone(),
        upstream: kept.upstream,
    };
    fixture.user.run(&restore).unwrap();
    assert_eq!(fixture.id("side"), at);
    assert_eq!(git(root, &["config", "branch.side.remote"]), "origin");
    let merge = git(root, &["config", "branch.side.merge"]);
    assert_eq!(merge, "refs/heads/gone");
    assert!(fixture.user.run(&restore).is_err(), "it is there again");
}

#[test]
fn a_dropped_stash_comes_back_first_with_its_name_and_new_files() {
    let fixture = fixture();
    let root = &fixture.root;
    fixture.write("new.txt", "new\n");
    git(root, &["stash", "push", "-q", "-u", "-m", "Older work"]);
    fixture.write("a.txt", "changed\n");
    git(root, &["stash", "push", "-q", "-m", "Newer work"]);
    let stash = fixture.id("stash@{1}");
    let drop = GitAction::StashDrop {
        stash: stash.clone(),
    };
    let kept = fixture.user.run_keeping(&drop, &AtomicBool::new(false));
    let message = kept.unwrap().message.unwrap();
    assert_eq!(message, "On main: Older work");
    let restore = GitAction::RestoreStash { stash, message };
    fixture.user.run(&restore).unwrap();
    let list = git(root, &["stash", "list", "--format=%gs"]);
    assert_eq!(list, "On main: Older work\nOn main: Newer work");
    git(root, &["stash", "pop", "-q"]);
    assert_eq!(fixture.status(), ["?? new.txt"]);
}
