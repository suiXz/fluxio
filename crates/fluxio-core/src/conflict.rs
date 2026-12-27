//! A file in conflict, split into blocks that one side, the other, or both change.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    /// Nobody changed these lines.
    Same,
    /// Only the side git calls "ours" changed them.
    Ours,
    /// Only the side git calls "theirs" changed them.
    Theirs,
    /// Both made the same change.
    Both,
    /// Both changed them, differently.
    Conflict,
}

/// One block, as line ranges in each version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub kind: ChunkKind,
    pub base: Range<usize>,
    pub ours: Range<usize>,
    pub theirs: Range<usize>,
}

/// The three versions of a file, line by line, each line with its own ending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreeWay {
    pub base: Vec<String>,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    pub chunks: Vec<Chunk>,
}

/// What the file looks like on each side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictShape {
    /// `ours` is the left column, `theirs` the right one.
    Text(ThreeWay),
    /// One side deleted the file, the other changed it.
    Deleted { by_left: bool },
    /// Not text that can be shown: only a whole version can be kept.
    Binary,
}

/// Who a column comes from: a branch, or a short SHA, and the title of its commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideLabel {
    pub name: String,
    pub summary: String,
}

/// Every file in conflict, and who their columns come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflicts {
    pub left: SideLabel,
    pub right: SideLabel,
    /// The same as in each file; also known when no file is left.
    pub left_is_ours: bool,
    /// By path; a file deleted by both sides is not there.
    pub files: Vec<ConflictFile>,
}

impl Default for Conflicts {
    fn default() -> Self {
        Self {
            left: SideLabel::default(),
            right: SideLabel::default(),
            left_is_ours: true,
            files: Vec::new(),
        }
    }
}

/// A file in conflict. Left is your own work, right is what comes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictFile {
    pub path: String,
    pub left: SideLabel,
    pub right: SideLabel,
    /// Whether the left column is what git calls "ours": not during a rebase.
    pub left_is_ours: bool,
    pub shape: ConflictShape,
    /// Ids of the versions in the index (base, ours, theirs), to notice that git replaced them.
    pub versions: [Option<String>; 3],
}
