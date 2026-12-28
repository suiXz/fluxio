mod common;

use common::make_demo;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use fluxio_app::model::ref_tree::{
    PanelRow, RefNode, RefSection, SectionKind, add_bare_remotes, flow_section, panel_rows,
    ref_tree, submodule_section, worktree_label, worktree_section,
};
use fluxio_core::{
    CommitId, GitFlow, GitRef, Head, RefKind, Remote, RepositoryReader, Submodule, Worktree,
    WorktreeHead,
};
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
            RefNode::Worktree { worktree, .. } => worktree.folder_name(),
            RefNode::Submodule(sub) => sub.path.clone(),
            RefNode::Remote(name) => name.clone(),
            RefNode::FlowGroup(kind, nodes) => format!("{kind:?}: {}", names(nodes).join(", ")),
        })
        .collect()
}

fn counts(tree: &[fluxio_app::model::ref_tree::RefSection]) -> Vec<(SectionKind, usize)> {
    tree.iter().map(|s| (s.kind, s.count)).collect()
}

#[test]
fn local_branches_are_grouped_by_prefix() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "", &HashMap::new());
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
    let remote = &ref_tree(&refs, &head, "", &HashMap::new())[1];
    assert_eq!((remote.kind, remote.count), (SectionKind::Remote, 2));
    assert_eq!(names(&remote.nodes), ["origin/"]);
}

#[test]
fn stashes_keep_their_order_and_tags_show_the_newest_version_first() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "", &HashMap::new());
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
    let tree = ref_tree(&refs, &head, "", &HashMap::new());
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
    let tree = ref_tree(&refs, &head, "EXPORT", &HashMap::new());
    assert_eq!(
        counts(&tree),
        [(SectionKind::Local, 1), (SectionKind::Remote, 1)]
    );
}

#[test]
fn colon_targets_a_remote() {
    let (_dir, refs, head) = demo_refs();
    let tree = ref_tree(&refs, &head, "origin:main", &HashMap::new());
    assert_eq!(counts(&tree), [(SectionKind::Remote, 1)]);
}

fn worktree(path: &str, head: WorktreeHead, main: bool) -> Worktree {
    Worktree {
        path: PathBuf::from(path),
        head,
        main,
        lock: None,
        missing: false,
    }
}

fn three_worktrees() -> Vec<Worktree> {
    let branch = |name: &str| WorktreeHead::Branch(name.into());
    vec![
        worktree("/work/fluxio", branch("main"), true),
        worktree(
            "/work/fluxio-bench",
            WorktreeHead::Detached(CommitId::new("4e8a1c2".repeat(5) + "abcde")),
            false,
        ),
        worktree("/work/fluxio-fix-login", branch("fix/login"), false),
    ]
}

#[test]
fn no_worktree_section_without_a_linked_worktree() {
    let alone = vec![worktree(
        "/work/fluxio",
        WorktreeHead::Branch("main".into()),
        true,
    )];
    assert_eq!(
        worktree_section(&alone, Path::new("/work/fluxio"), ""),
        None
    );
}

#[test]
fn the_worktree_section_lists_them_all_and_marks_the_current_one() {
    let section =
        worktree_section(&three_worktrees(), Path::new("/work/fluxio-fix-login"), "").unwrap();
    assert_eq!((section.kind, section.count), (SectionKind::Worktrees, 3));
    assert_eq!(
        names(&section.nodes),
        ["fluxio", "fluxio-bench", "fluxio-fix-login"]
    );
    let current: Vec<bool> = section
        .nodes
        .iter()
        .map(|node| matches!(node, RefNode::Worktree { current: true, .. }))
        .collect();
    assert_eq!(current, [false, false, true]);
}

#[test]
fn the_filter_keeps_the_worktrees_whose_branch_or_folder_matches() {
    let worktrees = three_worktrees();
    let here = Path::new("/work/fluxio");
    let by_branch = worktree_section(&worktrees, here, "LOGIN").unwrap();
    assert_eq!(names(&by_branch.nodes), ["fluxio-fix-login"]);
    let by_folder = worktree_section(&worktrees, here, "bench").unwrap();
    assert_eq!(names(&by_folder.nodes), ["fluxio-bench"]);
    assert_eq!(worktree_section(&worktrees, here, "nothing"), None);
}

#[test]
fn a_worktree_label_is_its_branch_or_its_detached_commit() {
    let worktrees = three_worktrees();
    assert_eq!(worktree_label(&worktrees[2]), "fix/login");
    assert_eq!(worktree_label(&worktrees[1]), "HEAD detached · 4e8a1c2");
}

fn submodule(path: &str, url: &str) -> Submodule {
    Submodule {
        name: path.into(),
        path: path.into(),
        url: url.into(),
        branch: None,
        expected: Some(CommitId::new("a".repeat(40))),
        current: Some(CommitId::new("a".repeat(40))),
        initialized: true,
        missing: false,
        modified: false,
        conflict: false,
        relation: Some((0, 0)),
    }
}

#[test]
fn no_submodule_section_without_a_submodule() {
    assert_eq!(submodule_section(&[], ""), None);
}

#[test]
fn the_submodule_section_lists_them_and_filters_by_path_or_url() {
    let subs = [
        submodule("docs/theme", "https://example.test/theme.git"),
        submodule("libs/parser", "https://example.test/parser.git"),
    ];
    let section = submodule_section(&subs, "").unwrap();
    assert_eq!((section.kind, section.count), (SectionKind::Submodules, 2));
    assert_eq!(names(&section.nodes), ["docs/theme", "libs/parser"]);
    let by_url = submodule_section(&subs, "PARSER.git").unwrap();
    assert_eq!(names(&by_url.nodes), ["libs/parser"]);
    assert_eq!(submodule_section(&subs, "nothing"), None);
}

#[test]
fn a_remote_without_a_branch_is_listed_too() {
    let (_dir, refs, head) = demo_refs();
    let remotes = ["backup", "origin", "upstream"].map(|name| Remote {
        name: name.into(),
        addresses: vec![format!("/srv/{name}")],
        push_addresses: Vec::new(),
        default_branch: None,
    });
    let remote_names = |filter: &str| {
        let mut tree = ref_tree(&refs, &head, filter, &HashMap::new());
        add_bare_remotes(&mut tree, &remotes, &refs, filter);
        let place = tree.iter().position(|s| s.kind == SectionKind::Remote);
        place.map(|i| (i, tree[i].count, names(&tree[i].nodes)))
    };
    let all = ["backup", "origin/", "upstream"].map(String::from).to_vec();
    assert_eq!(remote_names(""), Some((1, 2, all)));
    assert_eq!(remote_names("BACK"), Some((0, 0, vec!["backup".into()])));
    assert_eq!(remote_names("nothing"), None);
}

#[test]
fn the_branches_of_gitflow_are_named_without_their_prefix() {
    let (_dir, refs, head) = demo_refs();
    let flow = GitFlow::default();
    let section = flow_section(&flow, &refs, &head, "").unwrap();
    let shown = names(&section.nodes);
    assert!(shown[0].starts_with("Feature: ") && !shown[0].contains("feature/"));
    assert_eq!(shown[1..], ["Release: ", "Hotfix: "]);
    assert!(section.count > 0);
    // The filter reads the whole names, and drops the kinds without any.
    let filtered = flow_section(&flow, &refs, &head, "feature/").unwrap();
    assert_eq!((filtered.count, filtered.nodes.len()), (section.count, 1));
    assert!(flow_section(&flow, &refs, &head, "nothing like it").is_none());
}

#[test]
fn each_section_of_refs_has_its_color() {
    use SectionKind::{Flow, Local, Remote, Stashes, Tags};
    let lanes: HashSet<usize> = [Local, Remote, Stashes, Tags].map(SectionKind::lane).into();
    assert_eq!(lanes.len(), 4);
    // The branches of GitFlow are local ones.
    assert_eq!(Flow.lane(), Local.lane());
}

#[test]
fn a_folder_counts_the_refs_of_its_own_folders_too() {
    let leaf = |name: &str| RefNode::Leaf {
        name: name.into(),
        git_ref: GitRef {
            name: name.into(),
            full_name: format!("refs/tags/{name}"),
            kind: RefKind::Tag,
            target: CommitId::new("a".repeat(40)),
        },
        is_head: false,
    };
    let folder = |name: &str, path: &str, children| RefNode::Folder {
        name: name.into(),
        path: path.into(),
        children,
    };
    let inner = folder("b", "a/b", vec![leaf("x"), leaf("y")]);
    let section = RefSection {
        kind: SectionKind::Tags,
        count: 3,
        nodes: vec![folder("a", "a", vec![inner, leaf("z")])],
    };
    let rows = panel_rows(&[section], &HashSet::new(), &HashSet::new(), false);
    let PanelRow::Folder(folder) = &rows[1] else {
        panic!("{rows:?}");
    };
    assert_eq!((folder.section, folder.count), (SectionKind::Tags, 3));
    assert!(!folder.is_remote());
}
