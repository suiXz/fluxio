mod common;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use common::git;
use fluxio_core::CommitId;
use fluxio_git::actions::Git;
use fluxio_git::programs::TerminalEnv;
use fluxio_git::rehearsal::{Forecast, MOST_TRIED, Rehearsal, Stop, Untold};

fn commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
}

/// Four commits after the first: two that follow each other in `a.txt`, one apart, and a last one
/// in `a.txt`.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.name", "Dana"]);
    git(root, &["config", "user.email", "dana@example.test"]);
    commit(root, "a.txt", "zero\n", "zero");
    commit(root, "a.txt", "one\n", "one");
    commit(root, "a.txt", "two\n", "two");
    commit(root, "é b.txt", "apart\n", "apart");
    commit(root, "a.txt", "three\n", "three");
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
    let found = git(root, &["log", "--all", "--format=%H", "--grep", message]);
    CommitId::new(found.lines().next().unwrap())
}

fn told(root: &Path, last: &mut Option<Rehearsal>, order: &[&str]) -> Result<Forecast, Untold> {
    let order: Vec<CommitId> = order.iter().map(|message| named(root, message)).collect();
    let still = AtomicBool::new(false);
    engine(root).rehearse(last, &named(root, "zero"), &order, &still)
}

fn clean(total: usize) -> Result<Forecast, Untold> {
    Ok(Forecast {
        total,
        checked: total,
        stop: None,
    })
}

fn stops(total: usize, at: usize, doubtful: &[usize]) -> Result<Forecast, Untold> {
    Ok(Forecast {
        total,
        checked: total,
        stop: Some(Stop {
            at,
            files: vec!["a.txt".to_owned()],
            doubtful: doubtful.to_vec(),
        }),
    })
}

#[test]
fn a_plan_is_tried_out_and_nothing_is_written() {
    let dir = repo();
    let root = dir.path();
    let before = (git(root, &["count-objects"]), git(root, &["show-ref"]));
    let last = &mut None;
    assert_eq!(
        told(root, last, &["one", "two", "apart", "three"]),
        clean(4)
    );
    // From the same try: another order, and one that goes away.
    assert_eq!(
        told(root, last, &["one", "apart", "two", "three"]),
        clean(4)
    );
    let swapped = told(root, last, &["two", "one", "apart", "three"]);
    assert_eq!(swapped, stops(4, 0, &[1, 3]));
    assert_eq!(
        told(root, last, &["one", "apart", "three"]),
        stops(3, 2, &[])
    );
    assert_eq!(told(root, last, &["one", "two", "three"]), clean(3));
    assert_eq!(told(root, last, &[]), clean(0));
    let after = (git(root, &["count-objects"]), git(root, &["show-ref"]));
    assert_eq!(after, before);
    assert_eq!(git(root, &["status", "--porcelain"]), "");
}

#[test]
fn the_forecast_is_what_git_does() {
    let dir = repo();
    let root = dir.path();
    git(root, &["switch", "-q", "-c", "topic", "main~4"]);
    commit(root, "c.txt", "fine\n", "fine");
    commit(root, "a.txt", "mine\n", "mine");
    // The same change as on `main`: git leaves it out.
    git(root, &["switch", "-q", "-c", "copy", "main~4"]);
    git(root, &["cherry-pick", "main~3"]);
    commit(root, "d.txt", "more\n", "more");
    let foresee = |branch: &str| {
        let tip = |name: &str| CommitId::new(git(root, &["rev-parse", name]));
        let still = AtomicBool::new(false);
        engine(root).foresee_rebase(&tip("main"), &tip(branch), &still)
    };
    assert_eq!(foresee("topic"), stops(2, 1, &[]));
    assert_eq!(foresee("copy"), clean(1));
    git(root, &["rebase", "-q", "main", "copy"]);
}

#[test]
fn a_long_rebase_is_checked_up_to_a_point() {
    let dir = repo();
    let root = dir.path();
    let onto = named(root, "zero");
    let mut commits = vec![named(root, "one")];
    let tree = git(root, &["rev-parse", "main^{tree}"]);
    while commits.len() < MOST_TRIED + 1 {
        let parent = commits.last().unwrap().as_str();
        let next = git(root, &["commit-tree", &tree, "-p", parent, "-m", "next"]);
        commits.push(CommitId::new(next));
    }
    let still = AtomicBool::new(false);
    let told = engine(root).rehearse(&mut None, &onto, &commits, &still);
    let told = told.unwrap();
    assert_eq!((told.total, told.checked), (MOST_TRIED + 1, MOST_TRIED));
    assert_eq!(told.stop, None);
}

#[test]
fn a_try_stops_when_asked_and_says_when_it_cannot_tell() {
    let dir = repo();
    let root = dir.path();
    let onto = named(root, "zero");
    let commits = [named(root, "two")];
    let stopped = engine(root).rehearse(&mut None, &onto, &commits, &AtomicBool::new(true));
    assert_eq!(stopped, Err(Untold::Cancelled));
    let missing = [CommitId::new("1".repeat(40))];
    let untold = engine(root).rehearse(&mut None, &onto, &missing, &AtomicBool::new(false));
    assert_eq!(untold, Err(Untold::Unreadable));
}
