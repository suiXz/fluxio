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
