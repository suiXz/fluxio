mod common;

use std::path::{Path, PathBuf};

use common::git;
use fluxio_app::model::selection::Selection;
use fluxio_app::model::snapshot::RepoSnapshot;
use fluxio_git::GixRepository;

struct Graph {
    _dir: tempfile::TempDir,
    root: PathBuf,
    snapshot: RepoSnapshot,
}

fn commit(root: &Path, time: usize, message: &str) {
    let date = format!("@{} +0000", 1_700_000_000 + time * 60);
    let status = std::process::Command::new("git")
        .current_dir(root)
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Newest first: L3, M2, L2, M1, L1, Start. `login` has the L ones, `main` the M ones.
fn graph() -> Graph {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("graph");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.test"]);
    commit(&root, 0, "Start");
    git(&root, &["branch", "login"]);
    for (time, message) in ["L1", "M1", "L2", "M2", "L3"].iter().enumerate() {
        let branch = if message.starts_with('L') {
            "login"
        } else {
            "main"
        };
        git(&root, &["switch", "-q", branch]);
        commit(&root, time + 1, message);
    }
    git(&root, &["switch", "-q", "main"]);
    let snapshot = read(&root);
    Graph {
        _dir: dir,
        root,
        snapshot,
    }
}

fn read(root: &Path) -> RepoSnapshot {
    RepoSnapshot::load(&GixRepository::open(root).unwrap()).unwrap()
}

impl Graph {
    fn row(&self, summary: &str) -> usize {
        let mut commits = self.snapshot.commits.iter();
        commits.position(|c| c.summary == summary).unwrap()
    }

    fn names(&self, selection: &Selection) -> Vec<&str> {
        let rows = selection.rows(&self.snapshot).into_iter();
        rows.map(|row| self.snapshot.commits[row].summary.as_str())
            .collect()
    }

    fn name(&self, row: Option<usize>) -> &str {
        row.map_or("", |row| &self.snapshot.commits[row].summary)
    }

    /// The selection from one commit to another, with ⇧.
    fn extended(&self, from: &str, to: &str) -> Selection {
        let mut selection = Selection::default();
        let (from, to) = (self.row(from), self.row(to));
        let current = selection.extend_to(&self.snapshot, Some(from), to);
        assert_eq!(current, Some(to));
        selection
    }
}

#[test]
fn the_graph_mixes_the_two_branches() {
    let g = graph();
    let all: Vec<&str> = g.snapshot.commits.iter().map(|c| &*c.summary).collect();
    assert_eq!(all, ["L3", "M2", "L2", "M1", "L1", "Start"]);
}

#[test]
fn a_range_follows_the_branch_both_ways() {
    let g = graph();
    assert_eq!(g.names(&g.extended("L3", "L1")), ["L3", "L2", "L1"]);
    assert_eq!(g.names(&g.extended("L1", "L3")), ["L3", "L2", "L1"]);
    assert_eq!(g.names(&g.extended("M2", "Start")), ["M2", "M1", "Start"]);
}

#[test]
fn a_range_between_two_branches_takes_every_row() {
    let g = graph();
    assert_eq!(g.names(&g.extended("M2", "L1")), ["M2", "L2", "M1", "L1"]);
}

#[test]
fn a_range_goes_through_a_merge_by_its_first_parent() {
    let mut g = graph();
    git(&g.root, &["merge", "-q", "--no-ff", "-m", "Merge", "login"]);
    g.snapshot = read(&g.root);
    assert_eq!(g.names(&g.extended("Merge", "M1")), ["Merge", "M2", "M1"]);
}

#[test]
fn a_second_range_starts_from_the_same_commit() {
    let g = graph();
    let mut selection = g.extended("L2", "Start");
    let current = selection.extend_to(&g.snapshot, Some(g.row("Start")), g.row("L3"));
    assert_eq!(g.name(current), "L3");
    assert_eq!(g.names(&selection), ["L3", "L2"]);
}

#[test]
fn commits_are_added_and_taken_out_one_by_one() {
    let g = graph();
    let mut selection = Selection::default();
    let current = selection.toggle(&g.snapshot, Some(g.row("L3")), g.row("M1"));
    assert_eq!(g.name(current), "M1");
    let current = selection.toggle(&g.snapshot, current, g.row("Start"));
    assert_eq!(g.names(&selection), ["L3", "M1", "Start"]);
    // The current one leaves: the nearest takes its place.
    let current = selection.toggle(&g.snapshot, current, g.row("Start"));
    assert_eq!(g.name(current), "M1");
    let current = selection.toggle(&g.snapshot, current, g.row("L3"));
    assert_eq!(g.name(current), "M1");
    assert!(g.names(&selection).is_empty(), "a single one is left");
    // One commit stays selected.
    assert_eq!(selection.toggle(&g.snapshot, current, g.row("M1")), None);
}

#[test]
fn steps_take_one_row_more_or_less() {
    let g = graph();
    let mut selection = Selection::default();
    let current = selection.step(&g.snapshot, Some(g.row("L2")), true);
    let current = selection.step(&g.snapshot, current, true);
    assert_eq!(g.names(&selection), ["L2", "M1", "L1"]);
    let current = selection.step(&g.snapshot, current, false);
    assert_eq!(g.names(&selection), ["L2", "M1"]);
    let current = selection.step(&g.snapshot, current, false);
    assert_eq!(g.name(current), "L2");
    assert!(g.names(&selection).is_empty());
    let current = selection.step(&g.snapshot, current, false);
    assert_eq!(g.names(&selection), ["M2", "L2"]);
    let current = selection.step(&g.snapshot, current, false);
    assert_eq!(selection.step(&g.snapshot, current, false), None, "the top");
    assert_eq!(g.names(&selection), ["L3", "M2", "L2"]);
}

#[test]
fn a_step_back_leaves_the_other_branches_out() {
    let g = graph();
    let mut selection = g.extended("L3", "L1");
    let current = selection.step(&g.snapshot, Some(g.row("L1")), false);
    assert_eq!(g.name(current), "L2");
    assert_eq!(g.names(&selection), ["L3", "L2"]);
}

#[test]
fn a_stash_is_never_one_of_several() {
    let mut g = graph();
    std::fs::write(g.root.join("new.txt"), "new\n").unwrap();
    git(&g.root, &["stash", "-q", "--include-untracked"]);
    g.snapshot = read(&g.root);
    let stash = (0..g.snapshot.commits.len())
        .find(|row| g.snapshot.is_stash(*row))
        .unwrap();
    let top = Some(g.row("L3"));
    let mut selection = Selection::default();
    assert_eq!(selection.toggle(&g.snapshot, top, stash), None);
    assert_eq!(selection.extend_to(&g.snapshot, top, stash), None);
    // From a stash, the commit is selected alone.
    let current = selection.toggle(&g.snapshot, Some(stash), g.row("L3"));
    assert_eq!(g.name(current), "L3");
    let current = selection.extend_to(&g.snapshot, Some(stash), g.row("M1"));
    assert_eq!(g.name(current), "M1");
    assert!(selection.rows(&g.snapshot).is_empty());
    assert_eq!(selection.step(&g.snapshot, Some(stash), true), None);
    // The stash is on top: nothing above the first commit can be taken.
    assert_eq!(stash, 0);
    assert_eq!(selection.step(&g.snapshot, top, false), None);
}

#[test]
fn a_commit_gone_or_hidden_leaves_the_selection() {
    let g = graph();
    let mut selection = Selection::default();
    let current = selection.toggle(&g.snapshot, Some(g.row("L3")), g.row("M2"));
    selection.toggle(&g.snapshot, current, g.row("M1"));
    let hidden = g.snapshot.all_ref_names_except("main");
    let filtered = g.snapshot.filtered(&hidden);
    selection.retain_shown(&filtered);
    // Shown again, it does not come back.
    assert_eq!(g.names(&selection), ["M2", "M1"]);
}
