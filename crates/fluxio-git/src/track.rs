use std::collections::HashSet;

use fluxio_core::ReadError;
use gix::ObjectId;
use gix::object::tree::EntryMode;

use crate::convert::{backend, object_id};
use crate::diff::{RawChange, tree_changes};
use crate::refs::stashes;

/// Keeps the trees read for a commit at hand for its parent, which shares most of them.
const OBJECT_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// A file in one commit: mode and blob, or `None` when it does not exist there.
pub type Entry = Option<(EntryMode, ObjectId)>;

/// What is needed of a commit to follow a file through it.
pub struct Node {
    pub time: i64,
    pub tree: ObjectId,
    pub parents: Vec<ObjectId>,
}

/// Reads commits and looks files up in them, to follow one file through history.
pub struct Tracker {
    pub repo: gix::Repository,
    stashes: HashSet<ObjectId>,
}

impl Tracker {
    pub fn new(repo: &gix::Repository) -> Result<Self, ReadError> {
        let mut repo = repo.clone();
        repo.object_cache_size_if_unset(OBJECT_CACHE_BYTES);
        let stashes = stashes(&repo)?
            .iter()
            .filter_map(|stash| object_id(&stash.target))
            .collect();
        Ok(Self { repo, stashes })
    }

    pub fn node(&self, id: ObjectId) -> Result<Node, ReadError> {
        let commit = self.repo.find_commit(id).map_err(backend)?;
        let mut parents: Vec<ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        // The other parents of a stash only hold its index and untracked files.
        if self.stashes.contains(&id) {
            parents.truncate(1);
        }
        // Like git, a parent missing from a shallow clone is ignored.
        parents.retain(|id| self.repo.has_object(*id));
        Ok(Node {
            time: commit.time().map_err(backend)?.seconds,
            tree: commit.tree_id().map_err(backend)?.detach(),
            parents,
        })
    }

    pub fn tree_of(&self, commit: ObjectId) -> Result<ObjectId, ReadError> {
        let commit = self.repo.find_commit(commit).map_err(backend)?;
        Ok(commit.tree_id().map_err(backend)?.detach())
    }

    pub fn entry(&self, tree: ObjectId, path: &str) -> Result<Entry, ReadError> {
        let tree = self.repo.find_tree(tree).map_err(backend)?;
        let entry = tree.lookup_entry_by_path(path).map_err(backend)?;
        Ok(entry
            .filter(|entry| !entry.mode().is_tree())
            .map(|entry| (entry.mode(), entry.object_id())))
    }

    /// The rename from `old` to `new` that `wanted` accepts, as its old and new names.
    pub fn find_rename(
        &self,
        old: ObjectId,
        new: ObjectId,
        wanted: impl Fn(&str, &str) -> bool,
    ) -> Result<Option<(String, String)>, ReadError> {
        let old = self.repo.find_tree(old).map_err(backend)?;
        let new = self.repo.find_tree(new).map_err(backend)?;
        Ok(tree_changes(&self.repo, Some(&old), &new)?
            .into_iter()
            .filter_map(|RawChange { path, old_path, .. }| Some((old_path?, path)))
            .find(|(old, new)| wanted(old, new)))
    }
}
