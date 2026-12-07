use std::collections::HashSet;

use crate::commit::Commit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    /// Left by a merge for the user to resolve; only in uncommitted changes.
    Conflicted,
}

/// A file changed by a commit, compared to its first parent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: ChangeStatus,
    pub additions: u32,
    pub deletions: u32,
    pub is_binary: bool,
}

/// Where an uncommitted change is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeArea {
    /// On disk, not in the index yet.
    Unstaged,
    /// In the index: part of the next commit.
    Staged,
}

/// Uncommitted changes, each list sorted by path; a file can be in both.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkingChanges {
    pub unstaged: Vec<FileChange>,
    pub staged: Vec<FileChange>,
}

impl WorkingChanges {
    pub fn is_empty(&self) -> bool {
        self.unstaged.is_empty() && self.staged.is_empty()
    }

    /// Number of files; one in both lists counts once.
    pub fn file_count(&self) -> usize {
        let files = self.unstaged.iter().chain(&self.staged);
        files.map(|f| &f.path).collect::<HashSet<_>>().len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// How a line ends; `None` is a last line without a final newline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
    None,
}

/// One line of a hunk, without its line terminator; line numbers are 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub content: String,
    pub ending: LineEnding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub is_binary: bool,
    pub hunks: Vec<Hunk>,
}

/// A commit that changed a file, and the file's path in that commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRevision {
    pub commit: Commit,
    pub path: String,
    pub status: ChangeStatus,
}

/// A commit that wrote some lines of a file, and the file's path in that commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameOrigin {
    pub commit: Commit,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlamedLine {
    /// Without its line terminator.
    pub content: String,
    /// Index in `FileBlame::origins`; `None` when its commit could not be found.
    pub origin: Option<usize>,
}

/// Every line of a file with the commit that last changed it; no lines for a binary file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileBlame {
    pub path: String,
    pub is_binary: bool,
    pub lines: Vec<BlamedLine>,
    pub origins: Vec<BlameOrigin>,
}
