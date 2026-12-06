use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::rc::Rc;

use fluxio_core::{ChangeStatus, CommitId, FileRevision, ReadError};
use gix::ObjectId;
use gix::object::tree::EntryMode;

use crate::convert::{backend, object_id};
use crate::diff::{RawChange, find_commit_id, tree_changes};
use crate::refs::stashes;
use crate::walk::read_commit;

/// Keeps the trees read for a commit at hand for its parent, which shares most of them.
const OBJECT_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// The file in one commit: mode and blob, or `None` when it does not exist there.
type Entry = Option<(EntryMode, ObjectId)>;

/// A commit to look at, with the name of the file there.
struct Step {
    id: ObjectId,
    tree: ObjectId,
    parents: Vec<ObjectId>,
    path: Rc<str>,
    entry: Entry,
}

pub fn file_history(
    repo: &gix::Repository,
    from: &CommitId,
    path: &str,
) -> Result<Vec<FileRevision>, ReadError> {
    let mut repo = repo.clone();
    repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
    let from_id = find_commit_id(&repo, from)?;
    let from = (from_id, Rc::<str>::from(path));
    let Ok(head) = repo.head_id().map(|id| id.detach()) else {
        return Ok(Walk::run(&repo, &[from])?.revisions);
    };

    // The file may have another name on the current branch: start again from its latest one.
    let mut name = from.1.clone();
    let mut tried = HashSet::from([name.clone()]);
    let walk = loop {
        let walk = Walk::run(&repo, &[(head, name.clone())])?;
        let newer_name = walk
            .revisions
            .first()
            .map(|r| Rc::<str>::from(r.path.as_str()))
            .filter(|newer| tried.insert(newer.clone()));
        match newer_name {
            Some(newer) => name = newer,
            None => break walk,
        }
    };
    if walk.seen.contains(&from) {
        return Ok(walk.revisions);
    }
    // `from` goes first: it may come after HEAD within the same second, as a fresh stash does.
    Ok(Walk::run(&repo, &[from, (head, name)])?.revisions)
}

/// Walks back from some commits, newest first, through the parents that explain the file's content.
struct Walk<'r> {
    repo: &'r gix::Repository,
    stashes: HashSet<ObjectId>,
    steps: Vec<Step>,
    /// Committer time, then index in `steps`: the first found goes first.
    queue: BinaryHeap<(i64, Reverse<usize>)>,
    seen: HashSet<(ObjectId, Rc<str>)>,
    listed: HashSet<ObjectId>,
    revisions: Vec<FileRevision>,
}

impl<'r> Walk<'r> {
    fn run(repo: &'r gix::Repository, starts: &[(ObjectId, Rc<str>)]) -> Result<Self, ReadError> {
        let mut walk = Self {
            repo,
            stashes: stashes(repo)?
                .iter()
                .filter_map(|stash| object_id(&stash.target))
                .collect(),
            steps: Vec::new(),
            queue: BinaryHeap::new(),
            seen: HashSet::new(),
            listed: HashSet::new(),
            revisions: Vec::new(),
        };
        for (id, path) in starts {
            walk.push(*id, path.clone())?;
        }
        while let Some((_, Reverse(index))) = walk.queue.pop() {
            walk.visit(index)?;
        }
        Ok(walk)
    }

    fn push(&mut self, id: ObjectId, path: Rc<str>) -> Result<(), ReadError> {
        if !self.seen.insert((id, path.clone())) {
            return Ok(());
        }
        let commit = self.repo.find_commit(id).map_err(backend)?;
        let time = commit.time().map_err(backend)?.seconds;
        let tree = commit.tree_id().map_err(backend)?.detach();
        let mut parents: Vec<ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        // The other parents of a stash only hold its index and untracked files.
        if self.stashes.contains(&id) {
            parents.truncate(1);
        }
        // Like git, a parent missing from a shallow clone is ignored.
        parents.retain(|id| self.repo.has_object(*id));
        let entry = self.entry(tree, &path)?;
        self.queue.push((time, Reverse(self.steps.len())));
        self.steps.push(Step {
            id,
            tree,
            parents,
            path,
            entry,
        });
        Ok(())
    }

    fn visit(&mut self, index: usize) -> Result<(), ReadError> {
        let step = &mut self.steps[index];
        let (id, tree, entry, path) = (step.id, step.tree, step.entry, step.path.clone());
        let parents = std::mem::take(&mut step.parents);
        let mut parent_trees = Vec::with_capacity(parents.len());
        for &parent in &parents {
            let parent_tree = self.tree_of(parent)?;
            if parent_tree == tree || self.entry(parent_tree, &path)? == entry {
                // This parent alone explains the file, as in `git log -- <path>`.
                return self.push(parent, path);
            }
            parent_trees.push(parent_tree);
        }
        if parents.is_empty() && entry.is_none() {
            return Ok(());
        }

        let first = parent_trees.first().copied();
        let (status, name, parent_name) = self.change(first, tree, entry, &path)?;
        if self.listed.insert(id) {
            self.revisions.push(FileRevision {
                commit: read_commit(self.repo, id)?,
                path: name,
                status,
            });
        }
        for (i, parent) in parents.into_iter().enumerate() {
            let name = if i == 0 { &parent_name } else { &path };
            self.push(parent, name.clone())?;
        }
        Ok(())
    }

    /// What a commit did to the file since its first parent: status, name in the commit, name before.
    fn change(
        &self,
        parent_tree: Option<ObjectId>,
        tree: ObjectId,
        entry: Entry,
        path: &Rc<str>,
    ) -> Result<(ChangeStatus, String, Rc<str>), ReadError> {
        let same_name = |status| (status, path.to_string(), path.clone());
        let Some(parent_tree) = parent_tree else {
            return Ok(same_name(ChangeStatus::Added));
        };
        let before = self.entry(parent_tree, path)?;
        if before.is_some() && entry.is_some() {
            return Ok(same_name(ChangeStatus::Modified));
        }
        let is_rename = |change: &RawChange| match &change.old_path {
            Some(_) if entry.is_some() => change.path == **path,
            Some(old) => **old == **path,
            None => false,
        };
        let (old, new) = (
            self.repo.find_tree(parent_tree).map_err(backend)?,
            self.repo.find_tree(tree).map_err(backend)?,
        );
        let rename = tree_changes(self.repo, Some(&old), &new)?
            .into_iter()
            .find(is_rename);
        Ok(match rename {
            Some(RawChange {
                path,
                old_path: Some(old),
                ..
            }) => (ChangeStatus::Renamed, path, old.into()),
            _ if entry.is_some() => same_name(ChangeStatus::Added),
            _ => same_name(ChangeStatus::Deleted),
        })
    }

    fn tree_of(&self, commit: ObjectId) -> Result<ObjectId, ReadError> {
        let commit = self.repo.find_commit(commit).map_err(backend)?;
        Ok(commit.tree_id().map_err(backend)?.detach())
    }

    fn entry(&self, tree: ObjectId, path: &str) -> Result<Entry, ReadError> {
        let tree = self.repo.find_tree(tree).map_err(backend)?;
        let entry = tree.lookup_entry_by_path(path).map_err(backend)?;
        Ok(entry
            .filter(|entry| !entry.mode().is_tree())
            .map(|entry| (entry.mode(), entry.object_id())))
    }
}
