use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use fluxio_core::{
    CommitId, FlowKind, GitFlow, GitRef, Head, RefKind, Remote, Submodule, Worktree, WorktreeHead,
};
use rust_i18n::t;

use super::version_order::newest_first;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionKind {
    /// The branches of GitFlow, away from the other local ones.
    Flow,
    Local,
    /// The open pull requests, which some services call merge requests.
    Pulls {
        merges: bool,
    },
    Remote,
    Stashes,
    Tags,
    Worktrees,
    Submodules,
}

impl SectionKind {
    /// The lane of the graph that lends its color to the icons of the section.
    pub fn lane(self) -> usize {
        match self {
            // Local branches, whichever of the two sections they are in.
            SectionKind::Flow | SectionKind::Local => 0,
            SectionKind::Pulls { .. } => 1,
            SectionKind::Tags => 2,
            SectionKind::Stashes => 4,
            SectionKind::Remote => 5,
            SectionKind::Worktrees => 6,
            SectionKind::Submodules => 7,
        }
    }
}

/// A folder groups refs sharing a `prefix/`; `path` is the folder's full prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefNode {
    Folder {
        name: String,
        path: String,
        children: Vec<RefNode>,
    },
    Leaf {
        name: String,
        git_ref: GitRef,
        is_head: bool,
    },
    Worktree {
        worktree: Worktree,
        /// The one this window shows.
        current: bool,
    },
    Submodule(Submodule),
    /// The branches of GitFlow of one kind; often there are none.
    FlowGroup(FlowKind, Vec<RefNode>),
    /// A remote without any branch here: never fetched, or empty.
    Remote(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefSection {
    pub kind: SectionKind,
    pub count: usize,
    pub nodes: Vec<RefNode>,
}

/// Sections of the left panel; a non-empty filter drops sections and folders without matches.
/// The stashes that have a name show it.
pub fn ref_tree(
    refs: &[GitRef],
    head: &Head,
    filter: &str,
    stash_names: &HashMap<CommitId, String>,
) -> Vec<RefSection> {
    let needle = filter.trim().to_lowercase().replace(':', "/");
    let head_branch = match head {
        Head::Branch { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let matching = |kind: fn(&RefKind) -> bool| -> Vec<&GitRef> {
        refs.iter()
            .filter(|r| kind(&r.kind))
            .filter(|r| needle.is_empty() || r.name.to_lowercase().contains(&needle))
            .collect()
    };
    let stashes = refs.iter().filter(|r| r.kind == RefKind::Stash);
    let stashes = stashes
        .map(|r| (r, stash_names.get(&r.target).unwrap_or(&r.name)))
        .filter(|(_, name)| {
            let name = name.to_lowercase();
            // As it is typed, for a name is no path.
            name.contains(&needle) || name.contains(&filter.trim().to_lowercase())
        })
        .map(|(git_ref, name)| RefNode::Leaf {
            name: name.clone(),
            git_ref: git_ref.clone(),
            is_head: false,
        });

    let local = matching(|k| *k == RefKind::LocalBranch);
    let remote = matching(|k| matches!(k, RefKind::RemoteBranch { .. }));
    let tags = matching(|k| *k == RefKind::Tag);

    let sections = [
        (SectionKind::Local, tree(&local, head_branch)),
        (SectionKind::Remote, tree(&remote, None)),
        (SectionKind::Stashes, stashes.collect()),
        (SectionKind::Tags, newest_versions_first(tree(&tags, None))),
    ];
    sections
        .into_iter()
        .map(|(kind, nodes)| RefSection {
            kind,
            count: leaves(&nodes),
            nodes,
        })
        .filter(|section| needle.is_empty() || section.count > 0)
        .collect()
}

/// The section of GitFlow, its branches named without their prefix; a non-empty filter keeps the
/// branches whose whole name matches.
pub fn flow_section(
    flow: &GitFlow,
    refs: &[GitRef],
    head: &Head,
    filter: &str,
) -> Option<RefSection> {
    let needle = filter.trim().to_lowercase();
    let is_head = |name: &str| matches!(head, Head::Branch { name: head, .. } if head == name);
    let groups = FlowKind::ALL.into_iter().map(|wanted| {
        let of_kind = refs.iter().filter_map(|git_ref| {
            let (kind, name) = flow.part_of(&git_ref.name)?;
            let shown = git_ref.name.to_lowercase().contains(&needle);
            let is_one = git_ref.kind == RefKind::LocalBranch && kind == wanted && shown;
            is_one.then(|| RefNode::Leaf {
                name: name.to_owned(),
                git_ref: git_ref.clone(),
                is_head: is_head(&git_ref.name),
            })
        });
        let mut nodes: Vec<RefNode> = of_kind.collect();
        nodes.sort_by(|a, b| node_name(a).cmp(node_name(b)));
        RefNode::FlowGroup(wanted, nodes)
    });
    let nodes: Vec<RefNode> = groups
        .filter(|group| needle.is_empty() || leaves(std::slice::from_ref(group)) > 0)
        .collect();
    (!nodes.is_empty()).then(|| RefSection {
        kind: SectionKind::Flow,
        count: leaves(&nodes),
        nodes,
    })
}

/// Adds to the Remote section the remotes without any branch; a non-empty filter keeps those
/// whose name matches.
pub fn add_bare_remotes(
    sections: &mut Vec<RefSection>,
    remotes: &[Remote],
    refs: &[GitRef],
    filter: &str,
) {
    let needle = filter.trim().to_lowercase();
    let bare = remotes
        .iter()
        .filter(|remote| {
            let mut of_remotes = refs
                .iter()
                .filter(|r| matches!(r.kind, RefKind::RemoteBranch { .. }));
            !of_remotes.any(|r| remote.holds(&r.name))
        })
        .filter(|remote| remote.name.to_lowercase().contains(&needle));
    let bare: Vec<_> = bare.map(|r| RefNode::Remote(r.name.clone())).collect();
    if bare.is_empty() {
        return;
    }
    let place = sections.iter().position(|s| s.kind == SectionKind::Remote);
    let place = place.unwrap_or_else(|| {
        let after_local = usize::from(
            sections
                .first()
                .is_some_and(|s| s.kind == SectionKind::Local),
        );
        let section = RefSection {
            kind: SectionKind::Remote,
            count: 0,
            nodes: Vec::new(),
        };
        sections.insert(after_local, section);
        after_local
    });
    let nodes = &mut sections[place].nodes;
    nodes.extend(bare);
    nodes.sort_by(|a, b| node_name(a).cmp(node_name(b)));
}

/// The Worktrees section, once the repository has a linked worktree; a non-empty filter keeps
/// the worktrees whose branch or folder matches.
pub fn worktree_section(
    worktrees: &[Worktree],
    current: &Path,
    filter: &str,
) -> Option<RefSection> {
    if worktrees.iter().all(|worktree| worktree.main) {
        return None;
    }
    let needle = filter.trim().to_lowercase();
    let matches = |worktree: &Worktree| {
        let path = worktree.path.to_string_lossy().to_lowercase();
        let branch = worktree.branch().unwrap_or_default().to_lowercase();
        needle.is_empty() || path.contains(&needle) || branch.contains(&needle)
    };
    let nodes: Vec<RefNode> = worktrees
        .iter()
        .filter(|worktree| matches(worktree))
        .map(|worktree| RefNode::Worktree {
            current: worktree.path == current,
            worktree: worktree.clone(),
        })
        .collect();
    (needle.is_empty() || !nodes.is_empty()).then_some(RefSection {
        kind: SectionKind::Worktrees,
        count: nodes.len(),
        nodes,
    })
}

/// The Submodules section, once the repository declares one; a non-empty filter keeps the
/// submodules whose path or URL matches.
pub fn submodule_section(submodules: &[Submodule], filter: &str) -> Option<RefSection> {
    if submodules.is_empty() {
        return None;
    }
    let needle = filter.trim().to_lowercase();
    let matches = |sub: &Submodule| {
        let (path, url) = (sub.path.to_lowercase(), sub.url.to_lowercase());
        needle.is_empty() || path.contains(&needle) || url.contains(&needle)
    };
    let nodes: Vec<RefNode> = submodules
        .iter()
        .filter(|sub| matches(sub))
        .map(|sub| RefNode::Submodule(sub.clone()))
        .collect();
    (needle.is_empty() || !nodes.is_empty()).then_some(RefSection {
        kind: SectionKind::Submodules,
        count: nodes.len(),
        nodes,
    })
}

/// What a worktree has checked out, as its row says it.
pub fn worktree_label(worktree: &Worktree) -> String {
    match &worktree.head {
        WorktreeHead::Branch(name) | WorktreeHead::Unborn(name) => name.clone(),
        WorktreeHead::Detached(id) => t!("worktree.detached", sha = id.short()).into_owned(),
    }
}

#[derive(Default)]
struct Builder<'a> {
    folders: BTreeMap<String, Builder<'a>>,
    leaves: BTreeMap<String, &'a GitRef>,
}

fn tree(refs: &[&GitRef], head_branch: Option<&str>) -> Vec<RefNode> {
    let mut root = Builder::default();
    for git_ref in refs {
        let mut node = &mut root;
        let mut segments: Vec<&str> = git_ref.name.split('/').collect();
        let leaf = segments.pop().unwrap_or_default();
        for segment in segments {
            node = node.folders.entry(segment.to_owned()).or_default();
        }
        node.leaves.insert(leaf.to_owned(), git_ref);
    }
    build(root, "", head_branch)
}

fn build(builder: Builder<'_>, prefix: &str, head_branch: Option<&str>) -> Vec<RefNode> {
    let mut nodes: Vec<RefNode> = builder
        .folders
        .into_iter()
        .map(|(name, child)| {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            RefNode::Folder {
                children: build(child, &path, head_branch),
                name,
                path,
            }
        })
        .chain(
            builder
                .leaves
                .into_iter()
                .map(|(name, git_ref)| RefNode::Leaf {
                    is_head: git_ref.kind == RefKind::LocalBranch
                        && head_branch == Some(&git_ref.name),
                    git_ref: git_ref.clone(),
                    name,
                }),
        )
        .collect();
    nodes.sort_by(|a, b| node_name(a).cmp(node_name(b)));
    nodes
}

/// Tags of each folder sorted as versions, newest first, then its folders by name.
fn newest_versions_first(mut nodes: Vec<RefNode>) -> Vec<RefNode> {
    nodes.sort_by(|a, b| match (a, b) {
        (RefNode::Leaf { name: a, .. }, RefNode::Leaf { name: b, .. }) => newest_first(a, b),
        (RefNode::Leaf { .. }, RefNode::Folder { .. }) => std::cmp::Ordering::Less,
        (RefNode::Folder { .. }, RefNode::Leaf { .. }) => std::cmp::Ordering::Greater,
        _ => node_name(a).cmp(node_name(b)),
    });
    nodes
        .into_iter()
        .map(|node| match node {
            RefNode::Folder {
                name,
                path,
                children,
            } => RefNode::Folder {
                name,
                path,
                children: newest_versions_first(children),
            },
            leaf => leaf,
        })
        .collect()
}

fn node_name(node: &RefNode) -> &str {
    match node {
        RefNode::Folder { name, .. } | RefNode::Leaf { name, .. } | RefNode::Remote(name) => name,
        RefNode::Worktree { .. } | RefNode::Submodule(_) | RefNode::FlowGroup(..) => "",
    }
}

fn leaves(nodes: &[RefNode]) -> usize {
    nodes
        .iter()
        .map(|node| match node {
            RefNode::Folder { children, .. } | RefNode::FlowGroup(_, children) => leaves(children),
            RefNode::Remote(_) => 0,
            RefNode::Leaf { .. } | RefNode::Worktree { .. } | RefNode::Submodule(_) => 1,
        })
        .sum()
}

/// One row of the left panel once the tree is flattened, for a virtual list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelRow {
    Section {
        kind: SectionKind,
        count: usize,
        collapsed: bool,
    },
    Folder(FolderRow),
    Leaf {
        git_ref: GitRef,
        name: String,
        depth: usize,
        is_head: bool,
    },
    Worktree {
        worktree: Worktree,
        current: bool,
    },
    Submodule(Submodule),
    /// The name of a kind of branches of GitFlow, and whether there are none.
    FlowGroup(FlowKind, bool),
    /// A remote without any branch here.
    Remote(String),
    /// An open pull request, by number.
    Pull(u64),
    PullNote(PullNote),
}

/// What the section of the pull requests says in place of them, or under them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullNote {
    SignIn,
    Reading,
    Failed,
    Nothing,
    /// The service has others.
    More,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub section: SectionKind,
    pub key: String,
    pub name: String,
    pub depth: usize,
    pub expanded: bool,
    /// How many refs it holds, those of its own folders too.
    pub count: usize,
}

impl FolderRow {
    /// The first folders of the remote section are the remotes.
    pub fn is_remote(&self) -> bool {
        self.section == SectionKind::Remote && self.depth == 1
    }
}

/// Stable name of a section, used in element ids and folder keys.
pub fn section_title(kind: SectionKind) -> &'static str {
    match kind {
        SectionKind::Flow => "GitFlow",
        SectionKind::Local => "Local",
        SectionKind::Pulls { .. } => "Pulls",
        SectionKind::Remote => "Remote",
        SectionKind::Stashes => "Stashes",
        SectionKind::Tags => "Tags",
        SectionKind::Worktrees => "Worktrees",
        SectionKind::Submodules => "Submodules",
    }
}

/// Name of a section as shown, in the current language.
pub fn section_label(kind: SectionKind) -> String {
    match kind {
        SectionKind::Flow => t!("refs.section.flow"),
        SectionKind::Local => t!("refs.section.local"),
        SectionKind::Pulls { merges: false } => t!("refs.section.pulls"),
        SectionKind::Pulls { merges: true } => t!("refs.section.merges"),
        SectionKind::Remote => t!("refs.section.remote"),
        SectionKind::Stashes => t!("refs.section.stashes"),
        SectionKind::Tags => t!("refs.section.tags"),
        SectionKind::Worktrees => t!("refs.section.worktrees"),
        SectionKind::Submodules => t!("refs.section.submodules"),
    }
    .into_owned()
}

/// Key of a folder in the expanded set, e.g. "Local:feature".
pub fn folder_key(kind: SectionKind, path: &str) -> String {
    format!("{}:{path}", section_title(kind))
}

/// The remote a folder of the panel stands for, if any.
pub fn remote_of_folder<'a>(remotes: &'a [Remote], key: &str) -> Option<&'a Remote> {
    let mut remotes = remotes.iter();
    remotes.find(|r| folder_key(SectionKind::Remote, &r.name) == key)
}

/// Visible rows: collapsed sections hide their nodes; while filtering every folder is open.
pub fn panel_rows(
    sections: &[RefSection],
    expanded: &HashSet<String>,
    collapsed: &HashSet<SectionKind>,
    filtering: bool,
) -> Vec<PanelRow> {
    let mut rows = Vec::new();
    for section in sections {
        let is_collapsed = collapsed.contains(&section.kind);
        rows.push(PanelRow::Section {
            kind: section.kind,
            count: section.count,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            push_rows(
                &mut rows,
                section.kind,
                &section.nodes,
                1,
                expanded,
                filtering,
            );
        }
    }
    rows
}

fn leaf_count(nodes: &[RefNode]) -> usize {
    let count = |node: &RefNode| match node {
        RefNode::Folder { children, .. } => leaf_count(children),
        _ => 1,
    };
    nodes.iter().map(count).sum()
}

fn push_rows(
    rows: &mut Vec<PanelRow>,
    kind: SectionKind,
    nodes: &[RefNode],
    depth: usize,
    expanded: &HashSet<String>,
    filtering: bool,
) {
    for node in nodes {
        match node {
            RefNode::FlowGroup(flow, children) => {
                rows.push(PanelRow::FlowGroup(*flow, children.is_empty()));
                push_rows(rows, kind, children, depth, expanded, filtering);
            }
            RefNode::Folder {
                name,
                path,
                children,
            } => {
                let key = folder_key(kind, path);
                let open = filtering || expanded.contains(&key);
                rows.push(PanelRow::Folder(FolderRow {
                    section: kind,
                    key,
                    name: name.clone(),
                    depth,
                    expanded: open,
                    count: leaf_count(children),
                }));
                if open {
                    push_rows(rows, kind, children, depth + 1, expanded, filtering);
                }
            }
            RefNode::Leaf {
                name,
                git_ref,
                is_head,
            } => rows.push(PanelRow::Leaf {
                git_ref: git_ref.clone(),
                name: name.clone(),
                depth,
                is_head: *is_head,
            }),
            RefNode::Worktree { worktree, current } => rows.push(PanelRow::Worktree {
                worktree: worktree.clone(),
                current: *current,
            }),
            RefNode::Submodule(sub) => rows.push(PanelRow::Submodule(sub.clone())),
            RefNode::Remote(name) => rows.push(PanelRow::Remote(name.clone())),
        }
    }
}
