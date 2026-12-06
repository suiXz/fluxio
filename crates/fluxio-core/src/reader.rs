use crate::commit::{Commit, CommitDetails, CommitId};
use crate::diff::{FileChange, FileDiff};
use crate::refs::{GitRef, Head};

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("commit {0} not found")]
    CommitNotFound(CommitId),
    #[error("{path} is not changed in commit {commit}")]
    FileNotInCommit { commit: CommitId, path: String },
    #[error("git backend error: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Read-only access to a repository; implemented by the git adapter.
pub trait RepositoryReader: Send + Sync {
    fn head(&self) -> Result<Head, ReadError>;
    fn refs(&self) -> Result<Vec<GitRef>, ReadError>;
    /// Unordered; each commit once.
    fn commits(&self) -> Result<Vec<Commit>, ReadError>;
    /// Changes compared to the first parent (an empty tree for a root commit), sorted by path.
    fn commit_details(&self, id: &CommitId) -> Result<CommitDetails, ReadError>;
    /// Diff of one file of the commit, by its new path.
    fn file_diff(&self, id: &CommitId, path: &str) -> Result<FileDiff, ReadError>;
    /// Changes from the tree of `base` to the tree of `target`, sorted by path.
    fn compare(&self, base: &CommitId, target: &CommitId) -> Result<Vec<FileChange>, ReadError>;
    /// Diff of one file between two commits, by its path in `target`.
    fn compare_file_diff(
        &self,
        base: &CommitId,
        target: &CommitId,
        path: &str,
    ) -> Result<FileDiff, ReadError>;
}
