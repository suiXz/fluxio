//! The files a commit holds, changed by it or not.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Folder,
    File,
    Submodule,
}

/// What a folder of a commit holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    /// From the root of the repository.
    pub path: String,
    /// From the folder it was read in: a folder that only holds another one comes with it.
    pub name: String,
    pub kind: EntryKind,
}

/// A file as it is in a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileContent {
    /// Its lines, without their terminators.
    Text(Vec<String>),
    Binary,
    /// Kept by Git LFS, with its size.
    Large(u64),
}
