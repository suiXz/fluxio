use std::collections::HashSet;

use crate::commit::{Commit, CommitId};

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
    /// Sizes of a file kept by Git LFS, which is binary for Fluxio.
    pub lfs: Option<LfsSizes>,
    /// Its content is still on the server: its lines are not counted.
    pub is_missing: bool,
}

/// Bytes of a file before and after a change, when Git LFS keeps it: git only has a reference to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LfsSizes {
    /// `None` where there is no file.
    pub old: Option<u64>,
    pub new: Option<u64>,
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

impl DiffLine {
    /// From a line as it is in the file, its terminator included.
    pub fn new(kind: LineKind, old_line: Option<u32>, new_line: Option<u32>, raw: &str) -> Self {
        let (content, ending) = if let Some(content) = raw.strip_suffix("\r\n") {
            (content, LineEnding::CrLf)
        } else if let Some(content) = raw.strip_suffix('\n') {
            (content, LineEnding::Lf)
        } else {
            (raw, LineEnding::None)
        };
        Self {
            kind,
            old_line,
            new_line,
            content: content.to_owned(),
            ending,
        }
    }
}

/// The bytes of a file, as it is and once some lines of its diff are discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WithoutLines {
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// What taking back some lines of a commit does to the file as it is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RevertedLines {
    /// The file to write, under the name it has now.
    Ready { path: String, content: WithoutLines },
    /// The file does not have these changes any more.
    Already { path: String },
    /// The same lines were changed since, in another way.
    Changed { path: String },
    /// The file is not there any more.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

/// Unchanged lines left out of the hunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    /// Number of its first line in each version, from 1.
    pub old_start: u32,
    pub new_start: u32,
    /// The lines as they are in the file, terminators included.
    pub text: String,
}

impl Gap {
    pub fn line_count(&self) -> usize {
        self.text.split_inclusive('\n').count()
    }

    pub fn lines(&self) -> Vec<DiffLine> {
        let lines = self.text.split_inclusive('\n').zip(0..);
        lines
            .map(|(raw, i)| {
                let (old, new) = (Some(self.old_start + i), Some(self.new_start + i));
                DiffLine::new(LineKind::Context, old, new, raw)
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub is_binary: bool,
    pub lfs: Option<LfsSizes>,
    pub hunks: Vec<Hunk>,
    /// What is hidden before each hunk, then after the last one; empty without hunks.
    pub gaps: Vec<Gap>,
}

impl FileDiff {
    /// The commits of a submodule before and after, when the diff is the one git gives for a
    /// submodule: `Subproject commit <id>` lines only.
    pub fn submodule_commits(&self) -> Option<(Option<CommitId>, Option<CommitId>)> {
        const PREFIX: &str = "Subproject commit ";
        let lines: Vec<&DiffLine> = self.hunks.iter().flat_map(|h| &h.lines).collect();
        let (mut old, mut new) = (None, None);
        for line in lines.iter().filter(|line| line.kind != LineKind::Context) {
            let id = line.content.strip_prefix(PREFIX)?.trim_end();
            let valid = id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit());
            if !valid {
                return None;
            }
            let side = match line.kind {
                LineKind::Removed => &mut old,
                _ => &mut new,
            };
            *side = Some(CommitId::new(id.to_owned()));
        }
        (old.is_some() || new.is_some()).then_some((old, new))
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn line(kind: LineKind, content: &str) -> DiffLine {
        DiffLine {
            kind,
            old_line: None,
            new_line: None,
            content: content.into(),
            ending: LineEnding::Lf,
        }
    }

    fn diff(lines: Vec<DiffLine>) -> FileDiff {
        FileDiff {
            path: "libs/parser".into(),
            old_path: None,
            is_binary: false,
            lfs: None,
            hunks: vec![Hunk {
                old_start: 1,
                old_lines: 1,
                new_start: 1,
                new_lines: 1,
                lines,
            }],
            gaps: Vec::new(),
        }
    }

    #[test]
    fn a_submodule_diff_gives_both_commits() {
        let (a, b) = ("a".repeat(40), "b".repeat(40));
        let both = diff(vec![
            line(LineKind::Removed, &format!("Subproject commit {a}")),
            line(LineKind::Added, &format!("Subproject commit {b}")),
        ]);
        let ids = Some((Some(CommitId::new(a.clone())), Some(CommitId::new(b))));
        assert_eq!(both.submodule_commits(), ids);
        let added = diff(vec![line(
            LineKind::Added,
            &format!("Subproject commit {a}"),
        )]);
        assert_eq!(
            added.submodule_commits(),
            Some((None, Some(CommitId::new(a))))
        );
    }

    #[test]
    fn any_other_line_is_a_file() {
        let a = "a".repeat(40);
        let mixed = diff(vec![
            line(LineKind::Added, &format!("Subproject commit {a}")),
            line(LineKind::Added, "fn main() {}"),
        ]);
        assert_eq!(mixed.submodule_commits(), None);
        let short = diff(vec![line(LineKind::Added, "Subproject commit abc")]);
        assert_eq!(short.submodule_commits(), None);
        assert_eq!(diff(Vec::new()).submodule_commits(), None);
    }
}
