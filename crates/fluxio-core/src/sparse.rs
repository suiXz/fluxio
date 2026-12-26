//! What a work tree holds when it leaves folders out.

use std::collections::HashSet;

/// How the files on the disk are chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// These folders with all they hold. The files right in the folders around them, and at the
    /// root, always come too.
    Folders(Vec<String>),
    /// Patterns written by hand.
    Patterns,
}

impl OnDisk {
    /// Whether a file has its place on the disk.
    pub fn has(&self, path: &str) -> bool {
        let (OnDisk::Folders(chosen), Some((parent, _))) = (self, path.rsplit_once('/')) else {
            return true;
        };
        let holds = |folder: &str, other: &str| {
            let rest = other.strip_prefix(folder);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let mut chosen = chosen.iter();
        chosen.any(|folder| holds(folder, parent) || holds(parent, folder))
    }
}

/// A work tree that leaves files out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SparseTree {
    pub on_disk: OnDisk,
    /// The folders at the root, on the disk or not.
    pub top: Vec<String>,
    /// The files that are not on the disk.
    pub left_out: HashSet<String>,
}

impl SparseTree {
    /// How many folders of the root are on the disk, even in part.
    pub fn top_on_disk(&self) -> usize {
        let is_there = |folder: &&String| match &self.on_disk {
            OnDisk::Folders(chosen) => chosen.iter().any(|path| {
                let rest = path.strip_prefix(folder.as_str());
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            }),
            OnDisk::Patterns => true,
        };
        self.top.iter().filter(is_there).count()
    }
}
