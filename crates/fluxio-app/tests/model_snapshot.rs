mod common;

use common::{git, make_demo};
use fluxio_app::model::geometry::Dotted;
use fluxio_app::model::snapshot::{LabelKind, RefLabel, RepoSnapshot, Shape};
use fluxio_core::{GraphRow, RefKind};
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
        (s.commits.len(), s.graph.len(), s.graph.width()),
        (24, 24, 6)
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
        s.labels(row(&s, "Local work not pushed")),
        vec![branch("main", true, None, true)]
    );
    assert_eq!(
        s.labels(row(&s, "Merge topics a, b and c")),
        vec![branch("main", false, Some("origin"), false)]
    );
    assert_eq!(
        s.labels(row(&s, "Add logo")),
        vec![branch("feature/export", true, None, false)]
    );
}

#[test]
fn tags_are_labelled_stashes_are_not() {
    let (_dir, s) = demo_snapshot();
    assert_eq!(
        s.labels(row(&s, "Rename config")),
        vec![RefLabel {
            text: "v1.0".into(),
            kind: LabelKind::Tag
        }]
    );
    let stash = row(&s, "On main: WIP readme tweak");
    assert!(s.is_stash(stash));
    assert!(!s.is_stash(row(&s, "Rename config")));
    assert!(s.labels(stash).is_empty());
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
        s.labels(row(&s, "Local work not pushed")),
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
    let texts: Vec<&str> = s
        .labels(row(&s, "Local work not pushed"))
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
    assert!(s.graph.is_empty() && s.commits.is_empty());
    assert_eq!(s.head_row(), None);
    assert_eq!(s.graph.width(), 0);
}

fn summaries(s: &RepoSnapshot) -> Vec<&str> {
    s.commits.iter().map(|c| c.summary.as_str()).collect()
}

fn names(list: &[&str]) -> std::collections::HashSet<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn hiding_a_branch_removes_the_commits_only_it_reaches() {
    let (_dir, s) = demo_snapshot();
    let filtered = s.filtered(&names(&["gh-pages"]));
    assert!(!summaries(&filtered).contains(&"Publish docs"));
    assert_eq!(filtered.commits.len(), s.commits.len() - 1);
    assert!(
        labels(&filtered)
            .into_iter()
            .flatten()
            .all(|l| l.text != "gh-pages")
    );
    assert_eq!(filtered.graph.len(), filtered.commits.len());
    assert_eq!(filtered.hidden_count(), 1);
}

#[test]
fn a_hidden_branch_keeps_commits_other_branches_reach() {
    let (_dir, s) = demo_snapshot();
    let filtered = s.filtered(&names(&["topic/a"]));
    assert!(summaries(&filtered).contains(&"Topic a"));
    assert!(
        labels(&filtered)
            .into_iter()
            .flatten()
            .all(|l| l.text != "topic/a")
    );
}

#[test]
fn showing_only_one_branch_keeps_its_history() {
    let (_dir, s) = demo_snapshot();
    let filtered = s.filtered(&s.all_ref_names_except("main"));
    let kept = summaries(&filtered);
    assert!(kept.contains(&"Local work not pushed"));
    assert!(kept.contains(&"Initial commit"));
    assert!(!kept.contains(&"Publish docs"));
    assert!(!kept.contains(&"Report polish"));
    assert!(
        filtered.refs.len() == s.refs.len(),
        "the panel still lists every ref"
    );
}

#[test]
fn no_hidden_ref_gives_the_full_history() {
    let (_dir, s) = demo_snapshot();
    let filtered = s.filtered(&std::collections::HashSet::new());
    assert_eq!(summaries(&filtered), summaries(&s));
    assert_eq!(filtered.hidden_count(), 0);
}

#[test]
fn uncommitted_changes_sit_on_head_without_renumbering_the_commits() {
    let (_dir, plain) = demo_snapshot();
    let (_dir, s) = demo_snapshot();
    let s = s.with_working(true);
    assert!(s.has_working() && !plain.has_working());
    let ids = |s: &RepoSnapshot| s.commits.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&s), ids(&plain));
    assert_eq!(s.graph.len(), 24);

    let (working, head) = (s.working_row().unwrap(), s.head_row().unwrap());
    assert_eq!(working.lane, s.graph.lane(head));
    assert!(working.has_outgoing && !working.has_incoming);
    // Dotted from the working row down to HEAD, and no further.
    for row in 0..=head {
        assert!(s.dotted(row).lanes.contains(&working.lane), "row {row}");
    }
    assert!(!s.dotted(head + 1).lanes.contains(&working.lane));
    assert_eq!(every_line(&s.with_working(false)), every_line(&plain));
}

#[test]
fn tags_are_read_with_the_snapshot_and_kept_when_filtered() {
    let (dir, snapshot) = demo_snapshot();
    let tag = snapshot.tag("v1.0").unwrap();
    assert_eq!(tag.annotation.as_ref().unwrap().message, "Release 1.0");
    let commit = tag.commit.clone().unwrap();
    git(
        &dir.path().join("fixture/demo"),
        &["tag", "v1.1", commit.as_str()],
    );
    let snapshot = snapshot_of(&dir.path().join("fixture/demo"));
    let names: Vec<&str> = snapshot
        .tags_on(&commit)
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["v1.1", "v1.0"]);
    let hidden = ["v0.1".to_owned()].into_iter().collect();
    assert!(snapshot.filtered(&hidden).tag("v1.0").is_some());
    assert!(snapshot.with_working(true).tag("v1.0").is_some());
}

#[test]
fn the_row_of_the_uncommitted_changes_keeps_the_remotes() {
    let (_dir, snapshot) = demo_snapshot();
    let remotes = snapshot.remotes.clone();
    assert!(!remotes.is_empty());
    assert_eq!(snapshot.with_working(true).remotes, remotes);
}

#[test]
fn the_history_of_a_commit_goes_through_hidden_branches_too() {
    let (_dir, s) = demo_snapshot();
    let id = |summary: &str| s.commits[row(&s, summary)].id.clone();
    let (topic, export) = (id("Topic a"), id("Add logo"));
    let filtered = s.filtered(&["feature/export".to_owned()].into_iter().collect());
    let main = filtered.head.target().unwrap();
    let history = filtered.history_of(main);
    assert!(history.contains(main) && history.contains(&topic));
    assert!(!history.contains(&export));
    assert!(filtered.history_of(&export).contains(&id("Initial commit")));
}

/// Each branch counted at once has what `only_on` finds for it alone.
fn assert_counts_agree(s: &RepoSnapshot) {
    for git_ref in s.refs.iter().filter(|r| r.kind != RefKind::Stash) {
        let name = git_ref.full_name.as_str();
        assert_eq!(s.count_only_on(name), s.only_on(&[name]).len(), "{name}");
    }
}

#[test]
fn the_commits_of_each_branch_alone_are_counted_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let commit = |text: &str| git(&demo, &["commit", "-q", "--allow-empty", "-m", text]);
    git(&demo, &["switch", "-q", "-c", "alone", "main"]);
    commit("Alone");
    commit("Alone too");
    // Two names on one commit: neither keeps it alone.
    git(&demo, &["switch", "-q", "-c", "twin", "main"]);
    commit("Twice");
    git(&demo, &["branch", "-q", "other-twin"]);
    // A branch that starts from another one keeps only what it adds.
    git(&demo, &["switch", "-q", "-c", "above", "alone"]);
    commit("Above");
    git(&demo, &["switch", "-q", "main"]);

    let s = snapshot_of(&demo);
    let count = |name: &str| s.count_only_on(&format!("refs/heads/{name}"));
    assert_eq!((count("alone"), count("above"), count("twin")), (0, 1, 0));
    assert_eq!(s.count_only_on("refs/heads/nowhere"), 0);
    assert_counts_agree(&s);
    // Hidden branches keep their commits all the same.
    assert_counts_agree(&s.filtered(&s.all_ref_names_except("main")));

    git(&demo, &["branch", "-q", "-D", "above"]);
    let s = snapshot_of(&demo);
    assert_eq!(s.count_only_on("refs/heads/alone"), 2);
    // A HEAD on no branch keeps them too.
    git(&demo, &["switch", "-q", "--detach", "alone"]);
    let s = snapshot_of(&demo);
    assert_eq!(s.count_only_on("refs/heads/alone"), 0);
    assert_counts_agree(&s);
}

fn every_line(s: &RepoSnapshot) -> Vec<GraphRow> {
    s.graph.rows(0..s.graph.len())
}

fn labels(s: &RepoSnapshot) -> Vec<&[RefLabel]> {
    (0..s.commits.len()).map(|row| s.labels(row)).collect()
}

/// What the graph draws of a snapshot.
fn drawn(s: &RepoSnapshot) -> impl PartialEq + std::fmt::Debug + use<> {
    let names: Vec<Vec<RefLabel>> = labels(s).into_iter().map(<[_]>::to_vec).collect();
    (
        s.commits.iter().cloned().collect::<Vec<_>>(),
        every_line(s),
        names,
        s.working_row().cloned(),
        s.hidden_keys(),
        s.pinned().map(str::to_owned),
    )
}

#[test]
fn a_graph_is_the_same_read_with_its_shape_or_given_it_later() {
    let (dir, plain) = demo_snapshot();
    let reader = GixRepository::open(&dir.path().join("fixture/demo")).unwrap();
    let stash = plain.refs.iter().find(|r| r.kind == RefKind::Stash);
    let shape = Shape {
        hidden: plain.keys_of(&names(&[
            "gh-pages",
            "topic/a",
            stash.unwrap().name.as_str(),
        ])),
        working: true,
        pinned: Some("refs/heads/feature/export".into()),
        focus: None,
    };
    let read = RepoSnapshot::load_shaped(&reader, &shape, None, &mut |_| {}).unwrap();
    assert_eq!(read.hidden_count(), 3);
    assert!(read.has_working() && read.pinned() == shape.pinned.as_deref());
    assert_eq!(drawn(&read), drawn(&plain.shaped(&shape)));
    assert!(read.has_shape(&shape) && !plain.has_shape(&shape));
    // And back.
    assert_eq!(drawn(&read.shaped(&Shape::default())), drawn(&plain));
}

#[test]
fn a_shape_made_of_refs_that_are_gone_asks_for_nothing() {
    let (_dir, s) = demo_snapshot();
    let gone = Shape {
        hidden: ["nowhere".to_owned()].into(),
        working: false,
        pinned: Some("refs/heads/nowhere".into()),
        focus: None,
    };
    assert!(s.has_shape(&gone));
    assert_eq!(drawn(&s.shaped(&gone)), drawn(&s));
}

/// Every pair of refs compared as git does, whatever the graph shows.
fn assert_as_git(demo: &std::path::Path, s: &RepoSnapshot) {
    let list = |args: &[&str]| -> std::collections::BTreeSet<String> {
        let args = [&["rev-list"], args].concat();
        git(demo, &args).lines().map(str::to_owned).collect()
    };
    let refs = || s.refs.iter().filter(|r| r.kind != RefKind::Stash);
    for theirs in refs() {
        let id = theirs.target.as_str();
        for ours in refs() {
            let found = s.only_in(&theirs.target, &ours.target);
            let ids = found.ids().map(|id| id.to_string()).collect();
            let expected = list(&[id, &format!("^{}", ours.target)]);
            assert_eq!(expected, ids, "{} without {}", theirs.name, ours.name);
        }
        let left = list(&["-1", id, "--not", "--remotes"]);
        assert_eq!(s.is_pushed(&theirs.target), !left.contains(id), "{id}");
        let left = list(&["-1", id, "--not", "HEAD"]);
        assert_eq!(s.is_in_head(&theirs.target), !left.contains(id), "{id}");
    }
}

#[test]
fn histories_are_compared_as_git_does() {
    let dir = tempfile::tempdir().unwrap();
    let demo = make_demo(dir.path());
    let commit = |text: &str| git(&demo, &["commit", "-q", "--allow-empty", "-m", text]);
    let merge = |name: &str| git(&demo, &["merge", "-q", "--no-ff", "-m", "Merge", name]);
    // Two branches that merged each other, then a history of its own.
    git(&demo, &["switch", "-q", "-c", "left", "main"]);
    commit("Left");
    git(&demo, &["switch", "-q", "-c", "right", "main~1"]);
    commit("Right");
    merge("left~1");
    git(&demo, &["branch", "-q", "right-before"]);
    git(&demo, &["switch", "-q", "left"]);
    merge("right");
    git(&demo, &["switch", "-q", "right"]);
    merge("left~1");
    git(&demo, &["switch", "-q", "--orphan", "apart"]);
    commit("Apart");
    git(&demo, &["switch", "-q", "main"]);

    let s = snapshot_of(&demo);
    assert_as_git(&demo, &s);
    assert_as_git(&demo, &s.filtered(&s.all_ref_names_except("main")));
}

#[test]
fn a_history_where_nothing_moved_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let demo = common::make_demo(dir.path());
    let reader = fluxio_git::GixRepository::open(&demo).unwrap();
    let again = |old: &RepoSnapshot| {
        RepoSnapshot::load_shaped(&reader, &Shape::default(), Some(old), &mut |_| {}).unwrap()
    };
    let before = RepoSnapshot::load(&reader).unwrap();
    let same = again(&before);
    assert!(std::sync::Arc::ptr_eq(
        before.all_commits(),
        same.all_commits()
    ));
    common::git(&demo, &["commit", "-q", "--allow-empty", "-m", "New"]);
    let after = again(&same);
    assert_eq!(after.commits.len(), same.commits.len() + 1);
}
