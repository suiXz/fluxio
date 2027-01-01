use std::collections::HashSet;

use fluxio_core::ReadError;
use gix::ObjectId;
use gix::object::tree::EntryMode;
use gix::odb::pack::cache::lru::MemoryCappedHashmap;

use crate::convert::{backend, object_id};
use crate::diff::{RawChange, Renames, changes_with};
use crate::on_demand;
use crate::refs::stashes;

/// Keeps the trees read for a commit at hand for its parent, which shares most of them.
const OBJECT_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Keeps the objects that others are written as a change of: without it, each version of a file or
/// folder is unpacked again from the first one.
const PACK_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// Files that following a rename may bring from the server: past them, only the exact ones are told.
const MOST_RECEIVED: usize = 200;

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
        repo.objects
            .set_pack_cache(|| Box::new(MemoryCappedHashmap::new(PACK_CACHE_BYTES)));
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
        let found = |changes: Vec<RawChange>| {
            let names = changes
                .into_iter()
                .filter_map(|RawChange { path, old_path, .. }| Some((old_path?, path)));
            names.into_iter().find(|(old, new)| wanted(old, new))
        };
        let changes = |renames| changes_with(&self.repo, Some(&old), &new, renames);
        let similar = changes(Renames::Similar);
        if similar.is_ok() || on_demand::promisor(&self.repo).is_none() {
            return similar.map(found);
        }
        let exact = changes(Renames::Exact)?;
        // Only what appears or goes away can be a rename.
        let alone = |change: &RawChange| match (change.old, change.new) {
            (Some(side), None) | (None, Some(side)) => (!side.is_submodule).then_some(side.id),
            _ => None,
        };
        let candidates: Vec<ObjectId> = exact.iter().filter_map(alone).collect();
        let rename = found(exact);
        if rename.is_none()
            && on_demand::missing(&self.repo, candidates.iter().copied()).len() <= MOST_RECEIVED
        {
            on_demand::need(&self.repo, candidates)?;
        }
        Ok(rename)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_followed_with_what_was_unpacked_kept_at_hand() {
        let dir = tempfile::tempdir().unwrap();
        let repo = gix::init(dir.path()).unwrap();
        assert!(!repo.objects.has_pack_cache());

        let tracker = Tracker::new(&repo).unwrap();

        assert!(tracker.repo.objects.has_pack_cache());
        assert!(tracker.repo.objects.has_object_cache());
    }
}
