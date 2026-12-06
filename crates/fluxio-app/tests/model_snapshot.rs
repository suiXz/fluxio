mod common;

use common::{git, make_demo};
use fluxio_app::model::geometry::Dotted;
use fluxio_app::model::snapshot::{LabelKind, RefLabel, RepoSnapshot};
use fluxio_git::GixRepository;

fn snapshot_of(path: &std::path::Path) -> RepoSnapshot {
    RepoSnapshot::load(&GixRepository::open(path).unwrap()).unwrap()
}

fn demo_snapshot() -> (tempfile::TempDir, RepoSnapshot) {
    let dir = tempfile::tempdir().unwrap();
    let snapshot = snapshot_of(&make_demo(dir.path()));
    (dir, snapshot)
}

fn row(s: &RepoSnapshot, summary: &str) -> usize {
    s.commits.iter().position(|c| c.summary == summary).unwrap()
}

fn branch(text: &str, local: bool, remote: Option<&str>, head: bool) -> RefLabel {
    RefLabel {
        text: text.into(),
        kind: LabelKind::Branch {
            local,
            remote: remote.map(Into::into),
            head,
        },
    }
}

#[test]
fn sizes_match_the_history() {
    let (_dir, s) = demo_snapshot();
    assert_eq!(
        (s.commits.len(), s.rows.len(), s.labels.len(), s.max_lanes),
        (24, 24, 24, 6)
    );
}

#[test]
fn head_row_is_the_checked_out_commit() {
    let (_dir, s) = demo_snapshot();
    assert_eq!(s.head_row(), Some(row(&s, "Local work not pushed")));
}

#[test]
fn local_and_remote_labels_are_separate_on_different_commits() {
    let (_dir, s) = demo_snapshot();
    assert_eq!(
        s.labels[row(&s, "Local work not pushed")],
        vec![branch("main", true, None, true)]
    );
    assert_eq!(
        s.labels[row(&s, "Merge topics a, b and c")],
        vec![branch("main", false, Some("origin"), false)]
    );
    assert_eq!(
        s.labels[row(&s, "Add logo")],
        vec![branch("feature/export", true, None, false)]
    );
}

#[test]
fn tags_are_labelled_stashes_are_not() {
    let (_dir, s) = demo_snapshot();
    assert_eq!(
        s.labels[row(&s, "Rename config")],
        vec![RefLabel {
            text: "v1.0".into(),
            kind: LabelKind::Tag
        }]
    );
    let stash = row(&s, "On main: WIP readme tweak");
    assert!(s.is_stash(stash));
    assert!(!s.is_stash(row(&s, "Rename config")));
    assert!(s.labels[stash].is_empty());
}

#[test]
fn stash_links_are_dotted_down_to_their_base() {
    let (_dir, s) = demo_snapshot();
    let rows = (
        row(&s, "On main: WIP readme tweak"),
        row(&s, "On main: WIP notes"),
        row(&s, "Local work not pushed"),
    );
    assert_eq!(rows, (0, 1, 2));
    let dotted = |outgoing, lanes: &[usize]| Dotted {
        outgoing,
        lanes: lanes.to_vec(),
    };
    assert_eq!(s.dotted(0), dotted(true, &[]));
    assert_eq!(s.dotted(1), dotted(true, &[0]));
    assert_eq!(s.dotted(2), dotted(false, &[0, 1]));
    assert_eq!(s.dotted(3), Dotted::default());
}

#[test]
fn local_and_remote_on_the_same_commit_share_one_label() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["push", "-q", "origin", "main"]);
    let s = snapshot_of(&demo);
    assert_eq!(
        s.labels[row(&s, "Local work not pushed")],
        vec![branch("main", true, Some("origin"), true)]
    );
}

#[test]
fn head_branch_comes_first_then_branches_then_tags() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    git(&demo, &["branch", "aaa"]);
    git(&demo, &["tag", "t1"]);
    let s = snapshot_of(&demo);
    let texts: Vec<&str> = s.labels[row(&s, "Local work not pushed")]
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(texts, ["main", "aaa", "t1"]);
}

#[test]
fn empty_repository_gives_an_empty_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let s = snapshot_of(dir.path());
    assert!(s.rows.is_empty() && s.labels.is_empty() && s.commits.is_empty());
    assert_eq!(s.head_row(), None);
    assert_eq!(s.max_lanes, 0);
}
