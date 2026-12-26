use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::rc::Rc;

use fluxio_core::{ChangeStatus, CommitId, FileRevision, ReadError};
use gix::ObjectId;

use crate::diff::find_commit_id;
use crate::track::{Entry, Node, Tracker};
use crate::walk::read_commit;

/// A commit to look at, with the name of the file there.
struct Step {
    id: ObjectId,
    node: Node,
    path: Rc<str>,
    entry: Entry,
}

pub fn file_history(
    repo: &gix::Repository,
    from: &CommitId,
    path: &str,
) -> Result<Vec<FileRevision>, ReadError> {
    let tracker = Tracker::new(repo)?;
    let from_id = find_commit_id(repo, from)?;
    let from = (from_id, Rc::<str>::from(path));
    let Ok(head) = repo.head_id().map(|id| id.detach()) else {
        return Ok(Walk::run(&tracker, &[from])?.revisions);
    };

    // The file may have another name on the current branch: start again from its latest one.
    let mut name = from.1.clone();
    let mut tried = HashSet::from([name.clone()]);
    let walk = loop {
        let walk = Walk::run(&tracker, &[(head, name.clone())])?;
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
    Ok(Walk::run(&tracker, &[from, (head, name)])?.revisions)
}

/// Every version of a file in the history of a commit.
pub fn versions(tracker: &Tracker, from: ObjectId, path: &str) -> Result<Vec<ObjectId>, ReadError> {
    let walk = Walk::run(tracker, &[(from, Rc::from(path))])?;
    let entries = walk.steps.into_iter().filter_map(|step| step.entry);
    let files = entries.filter(|(mode, _)| !mode.is_commit());
    Ok(files.map(|(_, id)| id).collect())
}

/// Walks back from some commits, newest first, through the parents that explain the file's content.
struct Walk<'t> {
    tracker: &'t Tracker,
    steps: Vec<Step>,
    /// Committer time, then index in `steps`: the first found goes first.
    queue: BinaryHeap<(i64, Reverse<usize>)>,
    seen: HashSet<(ObjectId, Rc<str>)>,
    listed: HashSet<ObjectId>,
    revisions: Vec<FileRevision>,
}

impl<'t> Walk<'t> {
    fn run(tracker: &'t Tracker, starts: &[(ObjectId, Rc<str>)]) -> Result<Self, ReadError> {
        let mut walk = Self {
            tracker,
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
        let node = self.tracker.node(id)?;
        let entry = self.tracker.entry(node.tree, &path)?;
        self.queue.push((node.time, Reverse(self.steps.len())));
        self.steps.push(Step {
            id,
            node,
            path,
            entry,
        });
        Ok(())
    }

    fn visit(&mut self, index: usize) -> Result<(), ReadError> {
        let step = &mut self.steps[index];
        let (id, tree, entry, path) = (step.id, step.node.tree, step.entry, step.path.clone());
        let parents = std::mem::take(&mut step.node.parents);
        let mut parent_trees = Vec::with_capacity(parents.len());
        for &parent in &parents {
            let parent_tree = self.tracker.tree_of(parent)?;
            if parent_tree == tree || self.tracker.entry(parent_tree, &path)? == entry {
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
                commit: read_commit(&self.tracker.repo, id)?,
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
        let before = self.tracker.entry(parent_tree, path)?;
        if before.is_some() && entry.is_some() {
            return Ok(same_name(ChangeStatus::Modified));
        }
        let exists = entry.is_some();
        let rename = self.tracker.find_rename(parent_tree, tree, |old, new| {
            **path == *(if exists { new } else { old })
        })?;
        Ok(match rename {
            Some((old, new)) => (ChangeStatus::Renamed, new, old.into()),
            None if exists => same_name(ChangeStatus::Added),
            None => same_name(ChangeStatus::Deleted),
        })
    }
}
