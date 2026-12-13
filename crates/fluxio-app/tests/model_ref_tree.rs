mod common;

use common::make_demo;
use fluxio_app::model::ref_tree::{RefNode, SectionKind, ref_tree};
use fluxio_core::{GitRef, Head, RepositoryReader};
use fluxio_git::GixRepository;

fn demo_refs() -> (tempfile::TempDir, Vec<GitRef>, Head) {
    let dir = tempfile::tempdir().unwrap();
    let repo = GixRepository::open(&make_demo(dir.path())).unwrap();
    let (refs, head) = (repo.refs().unwrap(), repo.head().unwrap());
    (dir, refs, head)
}

/// Leaf names as they are, folder names with a trailing slash.
fn names(nodes: &[RefNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| match n {
            RefNode::Folder { name, .. } => format!("{name}/"),
            RefNode::Leaf { name, .. } => name.clone(),
        })
        .collect()
}

fn counts(tree: &[fluxio_app::model::ref_tree::RefSection]) -> Vec<(SectionKind, usize)> {
    tree.iter().map(|s| (s.kind, s.count)).collect()
}

#[test]
fn local_branches_are_grouped_by_prefix() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "");
    let local = &tree[0];
    assert_eq!((local.kind, local.count), (SectionKind::Local, 8));
    assert_eq!(
        names(&local.nodes),
        ["feature/", "gh-pages", "main", "topic/"]
    );
    assert!(matches!(
        &local.nodes[2],
        RefNode::Leaf { is_head: true, .. }
    ));
    let RefNode::Folder { children, path, .. } = &local.nodes[0] else {
        panic!("feature should be a folder");
    };
    assert_eq!(path, "feature");
    assert_eq!(names(children), ["export", "login", "report"]);
}

#[test]
fn remotes_get_one_folder_each() {
    let (_dir, refs, head) = demo_refs();
    let remote = &ref_tree(&refs, &head, "")[1];
    assert_eq!((remote.kind, remote.count), (SectionKind::Remote, 2));
    assert_eq!(names(&remote.nodes), ["origin/"]);
}

#[test]
fn stashes_keep_their_order_and_tags_show_the_newest_version_first() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "");
    assert_eq!(
        counts(&tree)[2..],
        [(SectionKind::Stashes, 2), (SectionKind::Tags, 2)]
    );
    assert_eq!(names(&tree[2].nodes), ["stash@{0}", "stash@{1}"]);
    assert_eq!(names(&tree[3].nodes), ["v1.0", "v0.1"]);
}

#[test]
fn tags_are_sorted_as_versions_in_each_folder() {
    let tag = |name: &str| GitRef {
        name: name.into(),
        full_name: format!("refs/tags/{name}"),
        kind: fluxio_core::RefKind::Tag,
        target: fluxio_core::CommitId::new("a".repeat(40)),
    };
    let refs: Vec<GitRef> = ["v0.9.0", "demo", "v0.10.0", "app/v1.2", "app/v1.10", "x/y"]
        .into_iter()
        .map(tag)
        .collect();
    let head = Head::Unborn {
        name: "main".into(),
    };
    let tree = ref_tree(&refs, &head, "");
    let tags = &tree.last().unwrap().nodes;
    assert_eq!(names(tags), ["v0.10.0", "v0.9.0", "demo", "app/", "x/"]);
    let RefNode::Folder { children, .. } = &tags[3] else {
        panic!("app/ is a folder");
    };
    assert_eq!(names(children), ["v1.10", "v1.2"]);
}

#[test]
fn filter_keeps_matching_refs_only() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "EXPORT");
    assert_eq!(
        counts(&tree),
        [(SectionKind::Local, 1), (SectionKind::Remote, 1)]
    );
}

#[test]
fn colon_targets_a_remote() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "origin:main");
    assert_eq!(counts(&tree), [(SectionKind::Remote, 1)]);
}
