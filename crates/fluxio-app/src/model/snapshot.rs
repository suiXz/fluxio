use std::collections::{HashMap, HashSet};

use fluxio_core::{
    Commit, CommitId, GitRef, GraphRow, Head, ReadError, RefKind, RepositoryReader, layout,
    order_commits,
};

use super::geometry::Dotted;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelKind {
    /// `remote` is set when a remote branch of the same name points to the same commit.
    Branch {
        local: bool,
        remote: Option<String>,
        head: bool,
    },
    Tag,
}

/// A ref name shown next to a commit; remote branches lose their remote prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefLabel {
    pub text: String,
    pub kind: LabelKind,
}

/// Everything the window shows about a repository, computed off the UI thread.
pub struct RepoSnapshot {
    pub head: Head,
    pub refs: Vec<GitRef>,
    pub commits: Vec<Commit>,
    pub rows: Vec<GraphRow>,
    pub labels: Vec<Vec<RefLabel>>,
    pub max_lanes: usize,
    index: HashMap<CommitId, usize>,
    stash_rows: HashSet<usize>,
    /// Lanes carrying a stash link in each row, below the stash itself.
    stash_links: HashMap<usize, Vec<usize>>,
}

impl RepoSnapshot {
    pub fn load(reader: &dyn RepositoryReader) -> Result<Self, ReadError> {
        let head = reader.head()?;
        let refs = reader.refs()?;
        let commits = order_commits(reader.commits()?);
        let rows = layout(&commits, head.target());
        let index: HashMap<CommitId, usize> = commits
            .iter()
            .enumerate()
            .map(|(row, c)| (c.id.clone(), row))
            .collect();
        let stash_rows: HashSet<usize> = refs
            .iter()
            .filter(|r| r.kind == RefKind::Stash)
            .filter_map(|r| index.get(&r.target).copied())
            .collect();
        let stash_links = stash_links(&stash_rows, &commits, &rows, &index);
        let labels = labels_by_row(&refs, &head, &index, commits.len());
        let max_lanes = rows.iter().map(GraphRow::width).max().unwrap_or(0);
        Ok(Self {
            head,
            refs,
            commits,
            rows,
            labels,
            max_lanes,
            index,
            stash_rows,
            stash_links,
        })
    }

    pub fn row_of(&self, id: &CommitId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn head_row(&self) -> Option<usize> {
        self.head.target().and_then(|id| self.row_of(id))
    }

    pub fn is_stash(&self, row: usize) -> bool {
        self.stash_rows.contains(&row)
    }

    pub fn dotted(&self, row: usize) -> Dotted {
        Dotted {
            outgoing: self.is_stash(row),
            lanes: self.stash_links.get(&row).cloned().unwrap_or_default(),
        }
    }
}

/// A stash's lane, from the row under it down to its base commit (or the bottom if it is missing).
fn stash_links(
    stash_rows: &HashSet<usize>,
    commits: &[Commit],
    rows: &[GraphRow],
    index: &HashMap<CommitId, usize>,
) -> HashMap<usize, Vec<usize>> {
    let mut links: HashMap<usize, Vec<usize>> = HashMap::new();
    for &stash in stash_rows {
        let base = commits[stash]
            .parents
            .first()
            .and_then(|parent| index.get(parent).copied())
            .unwrap_or(rows.len() - 1);
        for row in stash + 1..=base {
            links.entry(row).or_default().push(rows[stash].lane);
        }
    }
    for lanes in links.values_mut() {
        lanes.sort_unstable();
    }
    links
}

/// Head branch first, then other branches by name, then tags by name; stashes get none.
fn labels_by_row(
    refs: &[GitRef],
    head: &Head,
    index: &HashMap<CommitId, usize>,
    len: usize,
) -> Vec<Vec<RefLabel>> {
    let head_branch = match head {
        Head::Branch { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut branches: Vec<Vec<RefLabel>> = vec![Vec::new(); len];
    let mut tags: Vec<Vec<RefLabel>> = vec![Vec::new(); len];

    for git_ref in refs.iter().filter(|r| r.kind == RefKind::LocalBranch) {
        if let Some(&row) = index.get(&git_ref.target) {
            branches[row].push(RefLabel {
                text: git_ref.name.clone(),
                kind: LabelKind::Branch {
                    local: true,
                    remote: None,
                    head: head_branch == Some(git_ref.name.as_str()),
                },
            });
        }
    }
    for git_ref in refs {
        let RefKind::RemoteBranch { remote } = &git_ref.kind else {
            continue;
        };
        let Some(&row) = index.get(&git_ref.target) else {
            continue;
        };
        let text = git_ref
            .name
            .strip_prefix(&format!("{remote}/"))
            .unwrap_or(&git_ref.name)
            .to_owned();
        let same_local = branches[row].iter_mut().find(|l| {
            l.text == text
                && matches!(
                    l.kind,
                    LabelKind::Branch {
                        local: true,
                        remote: None,
                        ..
                    }
                )
        });
        match same_local {
            Some(label) => {
                if let LabelKind::Branch { remote: r, .. } = &mut label.kind {
                    *r = Some(remote.clone());
                }
            }
            None => branches[row].push(RefLabel {
                text,
                kind: LabelKind::Branch {
                    local: false,
                    remote: Some(remote.clone()),
                    head: false,
                },
            }),
        }
    }
    for git_ref in refs.iter().filter(|r| r.kind == RefKind::Tag) {
        if let Some(&row) = index.get(&git_ref.target) {
            tags[row].push(RefLabel {
                text: git_ref.name.clone(),
                kind: LabelKind::Tag,
            });
        }
    }

    branches
        .into_iter()
        .zip(tags)
        .map(|(mut branches, mut tags)| {
            branches.sort_by(|a, b| {
                let is_head = |l: &RefLabel| matches!(l.kind, LabelKind::Branch { head: true, .. });
                is_head(b)
                    .cmp(&is_head(a))
                    .then_with(|| a.text.cmp(&b.text))
            });
            tags.sort_by(|a, b| a.text.cmp(&b.text));
            branches.extend(tags);
            branches
        })
        .collect()
}
