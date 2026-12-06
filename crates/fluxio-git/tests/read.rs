mod common;

use std::collections::BTreeSet;

use common::{by_summary, fingerprint, git, make_demo, shared_demo};
use fluxio_core::{
    Head, RefKind, RepositoryReader, Timestamp, layout, order_commits, render_ascii,
};
use fluxio_git::GixRepository;

fn demo() -> GixRepository {
    GixRepository::open(shared_demo()).expect("open demo")
}

#[test]
fn head_is_main_at_last_local_commit() {
    let repo = demo();
    let commits = repo.commits().unwrap();
    let target = by_summary(&commits, "Local work not pushed").id.clone();
    assert_eq!(
        repo.head().unwrap(),
        Head::Branch {
            name: "main".into(),
            target
        }
    );
}

#[test]
fn refs_are_listed_by_kind_then_name() {
    let got: Vec<(String, RefKind)> = demo()
        .refs()
        .unwrap()
        .into_iter()
        .map(|r| (r.name, r.kind))
        .collect();
    let local = |n: &str| (n.to_string(), RefKind::LocalBranch);
    let remote = |n: &str| {
        (
            n.to_string(),
            RefKind::RemoteBranch {
                remote: "origin".into(),
            },
        )
    };
    assert_eq!(
        got,
        vec![
            local("feature/export"),
            local("feature/login"),
            local("feature/report"),
            local("gh-pages"),
            local("main"),
            local("topic/a"),
            local("topic/b"),
            local("topic/c"),
            remote("origin/feature/export"),
            remote("origin/main"),
            ("v0.1".into(), RefKind::Tag),
            ("v1.0".into(), RefKind::Tag),
            ("stash@{0}".into(), RefKind::Stash),
            ("stash@{1}".into(), RefKind::Stash),
        ]
    );
}

#[test]
fn annotated_tag_and_stashes_point_to_their_commits() {
    let repo = demo();
    let commits = repo.commits().unwrap();
    let refs = repo.refs().unwrap();
    let target_of = |name: &str| &refs.iter().find(|r| r.name == name).unwrap().target;
    assert_eq!(target_of("v1.0"), &by_summary(&commits, "Rename config").id);
    assert_eq!(
        target_of("stash@{0}"),
        &by_summary(&commits, "On main: WIP readme tweak").id
    );
    assert_eq!(
        target_of("stash@{1}"),
        &by_summary(&commits, "On main: WIP notes").id
    );
}

#[test]
fn commits_are_exactly_those_reachable_from_refs() {
    let commits = demo().commits().unwrap();
    let ours: BTreeSet<String> = commits.iter().map(|c| c.id.as_str().to_owned()).collect();
    let mut expected: BTreeSet<String> = git(
        shared_demo(),
        &["rev-list", "--branches", "--remotes", "--tags"],
    )
    .lines()
    .map(str::to_owned)
    .collect();
    expected.extend(
        git(shared_demo(), &["stash", "list", "--format=%H"])
            .lines()
            .map(str::to_owned),
    );
    assert_eq!(ours, expected);
    assert_eq!(commits.len(), ours.len());
}

#[test]
fn stash_keeps_only_its_first_parent() {
    let commits = demo().commits().unwrap();
    let base = by_summary(&commits, "Local work not pushed").id.clone();
    for summary in ["On main: WIP readme tweak", "On main: WIP notes"] {
        assert_eq!(by_summary(&commits, summary).parents, vec![base.clone()]);
    }
}

#[test]
fn author_and_committer_dates_are_read_separately() {
    let commits = demo().commits().unwrap();
    let logo = by_summary(&commits, "Add logo");
    assert_eq!(logo.author.name, "Bruno Petit");
    assert_eq!(
        logo.author.time,
        Timestamp {
            seconds: 1_735_689_600,
            offset_minutes: 60
        }
    );
    assert!(logo.committer.time.seconds > logo.author.time.seconds);
}

#[test]
fn demo_graph_snapshot() {
    let repo = demo();
    let ordered = order_commits(repo.commits().unwrap());
    let rows = layout(&ordered, repo.head().unwrap().target());
    let labels: Vec<&str> = ordered.iter().map(|c| c.summary.as_str()).collect();
    insta::assert_snapshot!("demo_graph", render_ascii(&rows, &labels));
}

#[test]
fn reading_never_writes_to_the_git_dir() {
    let dir = tempfile::tempdir().unwrap();
    let path = make_demo(dir.path());
    let before = fingerprint(&path.join(".git"));
    let repo = GixRepository::open(&path).unwrap();
    repo.head().unwrap();
    repo.refs().unwrap();
    let commits = repo.commits().unwrap();
    for commit in &commits {
        repo.commit_details(&commit.id).unwrap();
    }
    for summary in ["Fix date format", "Initial commit"] {
        let id = &by_summary(&commits, summary).id;
        for change in repo.commit_details(id).unwrap().changes {
            repo.file_diff(id, &change.path).unwrap();
        }
    }
    assert_eq!(fingerprint(&path.join(".git")), before);
}
