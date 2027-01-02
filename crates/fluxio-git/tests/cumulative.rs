//! What several commits change together.

mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::{ChangeStatus, CommitId, RepositoryReader};
use fluxio_git::GixRepository;
use fluxio_git::actions::Git;
use fluxio_git::cumulative::{Cumulative, LeftOut, MOST_TOGETHER, NoCumulative};
use fluxio_git::programs::TerminalEnv;
use fluxio_git::rehearsal::Untold;

fn commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
}

/// `one` and `three` follow each other in `a.txt`; `two`, between them, and `four` are apart.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Dana"]);
    git(root, &["config", "user.email", "dana@example.test"]);
    commit(root, "a.txt", "zero\n", "zero");
    commit(root, "a.txt", "one\n", "one");
    commit(root, "é b.txt", "apart\n", "two");
    commit(root, "a.txt", "three\n", "three");
    commit(root, "c.txt", "c\n", "four");
    dir
}

fn engine(root: &Path) -> Git {
    Git {
        program: "git".into(),
        env: TerminalEnv::default(),
        root: root.to_path_buf(),
    }
}

fn named(root: &Path, message: &str) -> CommitId {
    let whole = format!("^{message}$");
    let found = git(root, &["log", "--all", "--format=%H", "--grep", &whole]);
    CommitId::new(found.lines().next().unwrap())
}

fn told(root: &Path, chosen: &[&str]) -> Result<Cumulative, NoCumulative> {
    let chosen: Vec<CommitId> = chosen.iter().map(|message| named(root, message)).collect();
    engine(root).cumulative(&chosen, &AtomicBool::new(false))
}

/// The files that change, as the app reads them: status, path, lines added and removed.
fn changes(root: &Path, told: &Cumulative) -> Vec<(ChangeStatus, String, usize, usize)> {
    let reader = GixRepository::open(root).unwrap();
    let changes = reader.compare(&told.base, &told.target).unwrap();
    let mut changes: Vec<_> = changes
        .into_iter()
        .map(|c| (c.status, c.path, c.additions as usize, c.deletions as usize))
        .collect();
    changes.sort_by(|one, other| one.1.cmp(&other.1));
    changes
}

fn modified(path: &str) -> (ChangeStatus, String, usize, usize) {
    (ChangeStatus::Modified, path.to_owned(), 1, 1)
}

fn added(path: &str) -> (ChangeStatus, String, usize, usize) {
    (ChangeStatus::Added, path.to_owned(), 1, 0)
}

#[test]
fn commits_that_follow_each_other_are_read_from_end_to_end() {
    let dir = repo();
    let root = dir.path();
    let all = told(root, &["one", "two", "three"]).unwrap();
    assert_eq!(all.base, named(root, "zero"));
    assert_eq!(all.target, named(root, "three"));
    assert_eq!(
        (all.left_out, all.missing.clone()),
        (LeftOut::Between(0), None)
    );
    // The line changed twice counts once.
    assert_eq!(changes(root, &all), [modified("a.txt"), added("é b.txt")]);
}

#[test]
fn commits_apart_are_put_together_without_the_ones_between() {
    let dir = repo();
    let root = dir.path();
    let refs = git(root, &["show-ref"]);
    let apart = told(root, &["one", "four"]).unwrap();
    assert_eq!(apart.left_out, LeftOut::Between(2));
    assert!(apart.mixed.is_empty());
    assert_eq!(changes(root, &apart), [modified("a.txt"), added("c.txt")]);
    // The same again, and nothing moved.
    assert_eq!(told(root, &["one", "four"]).unwrap(), apart);
    assert_eq!(git(root, &["show-ref"]), refs);
    assert_eq!(git(root, &["status", "--porcelain"]), "");
}

#[test]
fn a_commit_that_needs_one_left_out_says_which() {
    let dir = repo();
    let root = dir.path();
    commit(root, "a.txt", "five\n", "five");
    let mixed = told(root, &["one", "two", "four", "five"]).unwrap();
    assert_eq!(mixed.mixed, ["a.txt"]);
    assert_eq!(mixed.missing, Some(named(root, "three")));
    // The other files are still right.
    let others = changes(root, &mixed);
    assert_eq!(others[1..], [added("c.txt"), added("é b.txt")]);
}

#[test]
fn the_first_commit_is_compared_with_nothing() {
    let dir = repo();
    let root = dir.path();
    let start = told(root, &["zero", "one"]).unwrap();
    assert_eq!(changes(root, &start), [added("a.txt")]);
    let apart = told(root, &["zero", "two"]).unwrap();
    assert_eq!(apart.left_out, LeftOut::Between(1));
    assert_eq!(changes(root, &apart), [added("a.txt"), added("é b.txt")]);
}

#[test]
fn a_file_added_then_removed_is_not_there() {
    let dir = repo();
    let root = dir.path();
    std::fs::remove_file(root.join("c.txt")).unwrap();
    git(root, &["commit", "-qam", "gone"]);
    let none = told(root, &["four", "gone"]).unwrap();
    assert_eq!(changes(root, &none), []);
}

#[test]
fn a_merge_counts_for_what_it_brings() {
    let dir = repo();
    let root = dir.path();
    git(root, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    commit(root, "s.txt", "s\n", "side one");
    commit(root, "t.txt", "t\n", "side two");
    git(root, &["checkout", "-q", "main"]);
    git(root, &["merge", "-q", "--no-ff", "-m", "joined", "side"]);
    let brought = [added("s.txt"), added("t.txt")];
    // The commit chosen with it came with it.
    let joined = told(root, &["side one", "joined"]).unwrap();
    assert_eq!(joined.left_out, LeftOut::Between(0));
    assert_eq!(changes(root, &joined), brought);
    let apart = told(root, &["one", "joined"]).unwrap();
    assert_eq!(changes(root, &apart)[1..], brought);
}

#[test]
fn commits_of_several_branches_are_put_together() {
    let dir = repo();
    let root = dir.path();
    git(root, &["checkout", "-q", "-b", "side", "HEAD~2"]);
    commit(root, "s.txt", "s\n", "beside");
    let both = told(root, &["four", "beside"]).unwrap();
    assert_eq!(both.left_out, LeftOut::Elsewhere);
    assert_eq!(changes(root, &both), [added("c.txt"), added("s.txt")]);
}

#[test]
fn a_long_selection_is_told_only_when_nothing_is_left_out() {
    let dir = repo();
    let root = dir.path();
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let mut ids = vec![named(root, "four")];
    for _ in 0..=MOST_TOGETHER + 1 {
        let parent = ids.last().unwrap().to_string();
        let made = ["commit-tree", tree.trim(), "-p", &parent, "-m", "more"];
        ids.push(CommitId::new(git(root, &made).trim()));
    }
    let never = AtomicBool::new(false);
    let whole = engine(root).cumulative(&ids, &never).unwrap();
    assert_eq!(whole.left_out, LeftOut::Between(0));
    ids.remove(1);
    let apart = engine(root).cumulative(&ids, &never);
    assert_eq!(apart, Err(NoCumulative::TooMany));
}

#[test]
fn what_cannot_be_told_says_why() {
    let dir = repo();
    let root = dir.path();
    let chosen = [named(root, "one"), named(root, "four")];
    let stopped = engine(root).cumulative(&chosen, &AtomicBool::new(true));
    assert_eq!(stopped, Err(NoCumulative::Untold(Untold::Cancelled)));
    let unknown = [chosen[0].clone(), CommitId::new("1".repeat(40))];
    let never = AtomicBool::new(false);
    for commits in [&unknown[..], &[]] {
        let said = engine(root).cumulative(commits, &never);
        assert_eq!(said, Err(NoCumulative::Untold(Untold::Unreadable)));
    }
}
