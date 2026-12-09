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
    /// Its text and state before each change, to find them again on undo.
    history: Vec<(String, BlockState)>,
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
                    history: Vec::new(),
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
        let (mut text, second) = (
            Self::side_text(three, chunk, first),
            Self::side_text(three, chunk, first.other()),
        );
        // A last line without its ending would run into the other side.
        if !text.is_empty() && !second.is_empty() && !text.ends_with('\n') {
            let crlf = text.contains("\r\n") || second.contains("\r\n");
            text.push_str(if crlf { "\r\n" } else { "\n" });
        }
        text.push_str(&second);
        self.replace_block(block, text, BlockState::Both(first))
    }

    fn replace_block(&mut self, block: usize, text: String, state: BlockState) -> Edit {
        let range = self.blocks[block].range.clone();
        let before = (
            self.text[range.clone()].to_owned(),
            self.blocks[block].state,
        );
        self.blocks[block].history.push(before);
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
        let (start, old_end, new_end) = narrowed(&self.text, after, start, old_end, new_end);
        if start == old_end && start == new_end {
            self.text = after.to_owned();
            return;
        }
        let grown = new_end as isize - old_end as isize;
        let moved = |at: usize| (at as isize + grown) as usize;
        let inserted = start == old_end;
        // Where the first block the change touches now ends: the next ones it touches follow it.
        let mut taken_until: Option<usize> = None;
        for block in &mut self.blocks {
            let range = block.range.clone();
            let touches = if range.is_empty() {
                start <= range.start && range.start <= old_end
            } else {
                let overlaps = start < range.end && old_end > range.start;
                overlaps || (inserted && range.start < start && start < range.end)
            };
            if !touches {
                if range.start >= old_end {
                    block.range = moved(range.start)..moved(range.end);
                }
                continue;
            }
            let before = (self.text[range.clone()].to_owned(), block.state);
            block.range = match taken_until {
                None => range.start.min(start)..moved(range.end.max(old_end)),
                Some(end) => end..end,
            };
            taken_until = Some(block.range.end);
            let now = &after[block.range.clone()];
            // Undo: the text is back to what it was before the last change.
            match block.history.last() {
                Some((text, _)) if text == now => {
                    block.state = block.history.pop().map_or(BlockState::Edited, |(_, s)| s);
                }
                _ => {
                    block.history.push(before);
                    block.state = BlockState::Edited;
                }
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

/// The smallest change that turns `before` into `after` within the reported one: an editor may
/// report the whole text, as when a dead key composes a character.
fn narrowed(
    before: &str,
    after: &str,
    start: usize,
    old_end: usize,
    new_end: usize,
) -> (usize, usize, usize) {
    let (Some(old), Some(new)) = (before.get(start..old_end), after.get(start..new_end)) else {
        return (start, old_end, new_end);
    };
    let head: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let (old, new) = (&old[head..], &new[head..]);
    let tail: usize = old
        .chars()
        .rev()
        .zip(new.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    (start + head, old_end - tail, new_end - tail)
}
