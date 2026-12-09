mod common;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use common::{git, make_demo};
use fluxio_app::model::snapshot::RepoSnapshot;
use fluxio_git::GixRepository;

fn demo() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    (dir, demo)
}

fn snapshot(path: &Path) -> RepoSnapshot {
    RepoSnapshot::load(&GixRepository::open(path).unwrap()).unwrap()
}

/// What git counts, as "ahead behind".
fn counted(demo: &Path, branch: &str, upstream: &str) -> (usize, usize) {
    let range = format!("{branch}...{upstream}");
    let said = git(demo, &["rev-list", "--left-right", "--count", &range]);
    let mut counts = said.split_whitespace().map(|n| n.parse().unwrap());
    (counts.next().unwrap(), counts.next().unwrap())
}

#[test]
fn counts_are_those_of_git() {
    let (_dir, demo) = demo();
    let pairs = [
        ("main", "origin/main"),
        ("feature/export", "origin/feature/export"),
        ("feature/report", "origin/main"),
        ("topic/a", "origin/feature/export"),
        ("gh-pages", "origin/main"),
    ];
    for (branch, upstream) in pairs {
        git(
            &demo,
            &["branch", "-q", "--set-upstream-to", upstream, branch],
        );
    }
    let snapshot = snapshot(&demo);
    for (branch, upstream) in pairs {
        let state = snapshot.branch_state(branch).unwrap();
        assert!(state.on_remote);
        let counts = (state.ahead, state.behind);
        assert_eq!(counts, counted(&demo, branch, upstream), "{branch}");
    }
    // Refs hidden from the graph do not change them.
    let hidden: HashSet<String> = ["main", "origin/main"].map(String::from).into();
    let filtered = snapshot.filtered(&hidden).with_working(true);
    for (branch, _) in pairs {
        assert_eq!(filtered.branch_state(branch), snapshot.branch_state(branch));
    }
}

#[test]
fn the_current_branch_counts_what_no_remote_has() {
    let (_dir, demo) = demo();
    git(&demo, &["switch", "-q", "-c", "new"]);
    git(&demo, &["commit", "-q", "--allow-empty", "-m", "Mine"]);
    let snapshot = snapshot(&demo);
    let state = snapshot.branch_state("new").unwrap();
    assert!(!state.on_remote);
    assert_eq!((state.ahead, state.behind), (2, 0));
}

#[test]
fn a_followed_branch_may_be_gone() {
    let (_dir, demo) = demo();
    let upstream = ["branch", "-q", "--set-upstream-to", "origin/main", "main"];
    git(&demo, &upstream);
    git(&demo, &["branch", "-q", "-r", "-d", "origin/main"]);
    let snapshot = snapshot(&demo);
    let state = snapshot.branch_state("main").unwrap();
    assert!(state.tracking.upstream.is_some() && !state.on_remote);
    assert!(state.ahead > 0);
}
