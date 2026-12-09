//! The text of a merge being resolved, and where each conflict is in it while the user chooses or
//! types.

use std::ops::Range;

use fluxio_core::{ChunkKind, ThreeWay};

/// A column: left is your own work, right is what comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockState {
    /// Still the original lines: to be chosen.
    Open,
    Taken(Side),
    /// Both sides, this one first.
    Both(Side),
    /// Changed by hand.
    Edited,
}

/// A conflict, as bytes of the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Its chunk in the `ThreeWay`.
    pub chunk: usize,
    pub range: Range<usize>,
    pub state: BlockState,
}

/// A change to apply to the editor that shows the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct MergeResult {
    text: String,
    blocks: Vec<Block>,
}

fn joined(lines: &[String], range: &Range<usize>) -> String {
    lines[range.clone()].concat()
}

impl MergeResult {
    /// What does not conflict is merged; each conflict shows the lines both sides started from.
    pub fn new(three: &ThreeWay) -> Self {
        let mut text = String::new();
        let mut blocks = Vec::new();
        for (index, chunk) in three.chunks.iter().enumerate() {
            let lines = match chunk.kind {
                ChunkKind::Same | ChunkKind::Ours | ChunkKind::Both => {
                    joined(&three.ours, &chunk.ours)
                }
                ChunkKind::Theirs => joined(&three.theirs, &chunk.theirs),
                ChunkKind::Conflict => joined(&three.base, &chunk.base),
            };
            let start = text.len();
            text.push_str(&lines);
            if chunk.kind == ChunkKind::Conflict {
                blocks.push(Block {
                    chunk: index,
                    range: start..text.len(),
                    state: BlockState::Open,
                });
            }
        }
        Self { text, blocks }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    fn side_text(three: &ThreeWay, chunk: usize, side: Side) -> String {
        let chunk = &three.chunks[chunk];
        match side {
            Side::Left => joined(&three.ours, &chunk.ours),
            Side::Right => joined(&three.theirs, &chunk.theirs),
        }
    }

    /// Puts one side in place of the block.
    pub fn take(&mut self, block: usize, side: Side, three: &ThreeWay) -> Edit {
        let text = Self::side_text(three, self.blocks[block].chunk, side);
        self.replace_block(block, text, BlockState::Taken(side))
    }

    /// Puts both sides in place of the block, `first` above the other.
    pub fn take_both(&mut self, block: usize, first: Side, three: &ThreeWay) -> Edit {
        let chunk = self.blocks[block].chunk;
        let text =
            Self::side_text(three, chunk, first) + &Self::side_text(three, chunk, first.other());
        self.replace_block(block, text, BlockState::Both(first))
    }

    fn replace_block(&mut self, block: usize, text: String, state: BlockState) -> Edit {
        let range = self.blocks[block].range.clone();
        self.text.replace_range(range.clone(), &text);
        let grown = text.len() as isize - range.len() as isize;
        let moved = |at: usize| (at as isize + grown) as usize;
        self.blocks[block].range = range.start..range.start + text.len();
        self.blocks[block].state = state;
        for later in &mut self.blocks[block + 1..] {
            later.range = moved(later.range.start)..moved(later.range.end);
        }
        Edit { range, text }
    }

    /// Follows a change typed in the result: bytes `start..old_end` became `start..new_end` of
    /// `after`, the whole text once changed.
    pub fn edited(&mut self, start: usize, old_end: usize, new_end: usize, after: &str) {
        let grown = new_end as isize - old_end as isize;
        let moved = |at: usize| (at as isize + grown) as usize;
        let inserted = start == old_end;
        for block in &mut self.blocks {
            let range = block.range.clone();
            let touches = if range.is_empty() {
                start <= range.start && range.start <= old_end
            } else {
                let overlaps = start < range.end && old_end > range.start;
                overlaps || (inserted && range.start < start && start < range.end)
            };
            if touches {
                let end = range.end.max(old_end);
                block.range = range.start.min(start)..moved(end);
                block.state = BlockState::Edited;
            } else if range.start >= old_end {
                block.range = moved(range.start)..moved(range.end);
            }
        }
        self.text = after.to_owned();
    }

    pub fn open_count(&self) -> usize {
        let open = self.blocks.iter().filter(|b| b.state == BlockState::Open);
        open.count()
    }

    pub fn is_complete(&self) -> bool {
        self.open_count() == 0
    }
}
