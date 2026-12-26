use crate::commit::CommitId;
use crate::diff::ChangeArea;

/// The two versions of a file that a diff compares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSource {
    /// A commit and its first parent.
    Commit(CommitId),
    /// A first commit, then a second one.
    Between(CommitId, CommitId),
    /// From a commit to the files on disk, or the other way round when `backwards` is set.
    Now { from: CommitId, backwards: bool },
    /// What is not committed yet.
    Working(ChangeArea),
}

/// A version of a file, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WholeFile {
    Here(Vec<u8>),
    /// Kept by Git LFS, and not on this computer yet: the bytes it will have, and what git has in
    /// its place, which tells Git LFS what to get.
    NotDownloaded {
        size: u64,
        pointer: Vec<u8>,
    },
    /// Not read, with its size.
    TooLarge(u64),
}

/// Both versions of a file; none on the side where there is no file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileVersions {
    pub old: Option<WholeFile>,
    pub new: Option<WholeFile>,
}
