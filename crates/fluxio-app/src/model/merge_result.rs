//! The text of a merge being resolved, and where each conflict is in it while the user chooses or
//! types.

use std::collections::BTreeSet;
use std::ops::Range;

use fluxio_core::{ChunkKind, ThreeWay, WordMerge, changed_words, merge_words};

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
    /// Some lines of the sides, the ones of this side first.
    Lines(Side),
    /// Both sides, word by word: they change different words.
    Merged,
    /// The original lines, chosen over both sides.
    Original,
    /// Changed by hand.
    Edited,
}

fn index_of(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
    }
}

/// A conflict, or a change merged by itself, as bytes of the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// Its chunk in the `ThreeWay`.
    pub chunk: usize,
    pub range: Range<usize>,
    pub state: BlockState,
    /// The lines taken one by one, as they were when `state` last was `Lines`: those of the left,
    /// then those of the right, from the first of the conflict.
    picked: Picked,
    /// Its text and state before each change, to find them again on undo.
    history: Vec<(String, BlockState)>,
}

type Picked = [BTreeSet<usize>; 2];

/// A change to apply to the editor that shows the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// The words of a conflict, known once and for all when the file is opened.
#[derive(Clone, Debug)]
struct Words {
    /// The bytes each side changed, in its own lines.
    changed: [Vec<Range<usize>>; 2],
    /// Both sides together, when the conflict is a simple one.
    merge: Option<WordMerge>,
}

#[derive(Clone, Debug)]
pub struct MergeResult {
    text: String,
    words: Vec<Words>,
    blocks: Vec<Block>,
    /// What only one side changed, merged by itself: `Taken`, or `Open` once taken out.
    changes: Vec<Block>,
    /// The side each of these changes comes from.
    change_sides: Vec<Side>,
    /// The result before and after each gesture on several blocks: undo and redo come back to them.
    gestures: Vec<Marked>,
}

/// A text of the result, with its conflicts and the changes merged by themselves.
type Marked = (String, Vec<Block>, Vec<Block>);

fn joined(lines: &[String], range: &Range<usize>) -> String {
    lines[range.clone()].concat()
}

/// The lines of a side in a chunk.
fn side_lines(three: &ThreeWay, chunk: usize, side: Side) -> &[String] {
    let chunk = &three.chunks[chunk];
    match side {
        Side::Left => &three.ours[chunk.ours.clone()],
        Side::Right => &three.theirs[chunk.theirs.clone()],
    }
}

/// Texts one above the other: a last line without its ending would run into the next one.
fn stacked<'a>(three: &ThreeWay, texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut whole = String::new();
    for text in texts.into_iter().filter(|text| !text.is_empty()) {
        if !whole.is_empty() && !whole.ends_with('\n') {
            let sides = [&three.ours, &three.theirs];
            let crlf = sides.into_iter().flatten().any(|l| l.ends_with("\r\n"));
            whole.push_str(if crlf { "\r\n" } else { "\n" });
        }
        whole.push_str(text);
    }
    whole
}

impl MergeResult {
    /// What does not conflict is merged; each conflict shows the lines both sides started from.
    pub fn new(three: &ThreeWay) -> Self {
        let mut text = String::new();
        let (mut blocks, mut words) = (Vec::new(), Vec::new());
        let (mut changes, mut change_sides) = (Vec::new(), Vec::new());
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
            let side = match chunk.kind {
                ChunkKind::Ours => Some(Side::Left),
                ChunkKind::Theirs => Some(Side::Right),
                ChunkKind::Same | ChunkKind::Both | ChunkKind::Conflict => None,
            };
            let block = |state| Block {
                chunk: index,
                range: start..text.len(),
                state,
                picked: Picked::default(),
                history: Vec::new(),
            };
            if let Some(side) = side {
                changes.push(block(BlockState::Taken(side)));
                change_sides.push(side);
            }
            if chunk.kind == ChunkKind::Conflict {
                let ours = joined(&three.ours, &chunk.ours);
                let theirs = joined(&three.theirs, &chunk.theirs);
                words.push(Words {
                    changed: [&ours, &theirs].map(|side| changed_words(&lines, side)),
                    merge: merge_words(&lines, &ours, &theirs),
                });
                blocks.push(block(BlockState::Open));
            }
        }
        Self {
            text,
            words,
            blocks,
            changes,
            change_sides,
            gestures: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// What only one side changed, in order.
    pub fn changes(&self) -> &[Block] {
        &self.changes
    }

    /// The side that made a change merged by itself.
    pub fn change_side(&self, change: usize) -> Side {
        self.change_sides[change]
    }

    /// Takes a change merged by itself out of the result, or puts it back.
    pub fn toggle_change(&mut self, change: usize, three: &ThreeWay) -> Edit {
        let Block { chunk, state, .. } = self.changes[change];
        let side = self.change_sides[change];
        let (text, state) = match state {
            BlockState::Taken(_) => (Self::base_text(three, chunk), BlockState::Open),
            _ => (Self::side_text(three, chunk, side), BlockState::Taken(side)),
        };
        self.replace_chunk(chunk, text, state)
    }

    fn base_text(three: &ThreeWay, chunk: usize) -> String {
        joined(&three.base, &three.chunks[chunk].base)
    }

    fn side_text(three: &ThreeWay, chunk: usize, side: Side) -> String {
        side_lines(three, chunk, side).concat()
    }

    /// Puts one side in place of the block.
    pub fn take(&mut self, block: usize, side: Side, three: &ThreeWay) -> Edit {
        let text = Self::side_text(three, self.blocks[block].chunk, side);
        self.replace_block(block, text, BlockState::Taken(side))
    }

    /// Puts both sides in place of the block, `first` above the other.
    pub fn take_both(&mut self, block: usize, first: Side, three: &ThreeWay) -> Edit {
        let chunk = self.blocks[block].chunk;
        let sides = [first, first.other()].map(|side| Self::side_text(three, chunk, side));
        let text = stacked(three, sides.iter().map(String::as_str));
        self.replace_block(block, text, BlockState::Both(first))
    }

    /// Whether the lines of a conflict are taken one by one: there are several, and nothing was
    /// typed over them.
    pub fn has_lines(&self, block: usize, three: &ThreeWay) -> bool {
        let Block { chunk, state, .. } = self.blocks[block];
        let mut sides = [Side::Left, Side::Right].into_iter();
        state != BlockState::Edited && sides.any(|side| side_lines(three, chunk, side).len() > 1)
    }

    /// The lines of a side that are in the result, from the first of the conflict.
    pub fn taken_lines(&self, block: usize, side: Side, three: &ThreeWay) -> BTreeSet<usize> {
        let block = &self.blocks[block];
        let all = || (0..side_lines(three, block.chunk, side).len()).collect();
        match block.state {
            BlockState::Taken(taken) if taken == side => all(),
            BlockState::Both(_) => all(),
            BlockState::Lines(_) => block.picked[index_of(side)].clone(),
            BlockState::Open
            | BlockState::Taken(_)
            | BlockState::Merged
            | BlockState::Original
            | BlockState::Edited => BTreeSet::new(),
        }
    }

    /// Takes a line of a side, or takes it out when it is in the result.
    pub fn toggle_line(
        &mut self,
        block: usize,
        side: Side,
        line: usize,
        three: &ThreeWay,
    ) -> Option<Edit> {
        let is_taken = self.taken_lines(block, side, three).contains(&line);
        self.set_lines(block, side, line..line + 1, !is_taken, three)
    }

    /// Takes some lines of a side, or takes them out. The result has the lines of a side, then
    /// those of the other, each in the order of its file; without any, the conflict is open again.
    pub fn set_lines(
        &mut self,
        block: usize,
        side: Side,
        lines: Range<usize>,
        is_taken: bool,
        three: &ThreeWay,
    ) -> Option<Edit> {
        if !self.has_lines(block, three) {
            return None;
        }
        let mut picked = [Side::Left, Side::Right].map(|side| self.taken_lines(block, side, three));
        let count = side_lines(three, self.blocks[block].chunk, side).len();
        for line in lines.start..lines.end.min(count) {
            match is_taken {
                true => picked[index_of(side)].insert(line),
                false => picked[index_of(side)].remove(&line),
            };
        }
        let first = match self.blocks[block].state {
            BlockState::Lines(first) | BlockState::Both(first) => first,
            _ => Side::Left,
        };
        self.put_lines(block, first, picked, three)
    }

    /// Puts the lines taken from the other side first; none unless both sides have some.
    pub fn swap_lines(&mut self, block: usize, three: &ThreeWay) -> Option<Edit> {
        let BlockState::Lines(first) = self.blocks[block].state else {
            return None;
        };
        let picked = self.blocks[block].picked.clone();
        if picked.iter().any(BTreeSet::is_empty) {
            return None;
        }
        self.put_lines(block, first.other(), picked, three)
    }

    fn put_lines(
        &mut self,
        block: usize,
        first: Side,
        picked: Picked,
        three: &ThreeWay,
    ) -> Option<Edit> {
        let chunk = self.blocks[block].chunk;
        let of = |side: Side| {
            let lines = side_lines(three, chunk, side);
            let picked = picked[index_of(side)].iter();
            picked.map(|&line| lines[line].as_str())
        };
        // The same as taking a side, or both, when that is what the lines come to.
        let [left, right] = [Side::Left, Side::Right].map(|side| {
            let (all, picked) = (side_lines(three, chunk, side), &picked[index_of(side)]);
            (picked.is_empty(), picked.len() == all.len())
        });
        let state = match (left, right) {
            ((true, _), (true, _)) => BlockState::Open,
            ((_, true), (true, _)) => BlockState::Taken(Side::Left),
            ((true, _), (_, true)) => BlockState::Taken(Side::Right),
            ((_, true), (_, true)) => BlockState::Both(first),
            _ => BlockState::Lines(first),
        };
        let text = match state {
            BlockState::Open => Self::base_text(three, chunk),
            _ => stacked(three, of(first).chain(of(first.other()))),
        };
        // A gesture: undo and redo find the lines taken with the text.
        self.gesture(|result| {
            result.replace_block(block, text, state);
            result.blocks[block].picked = picked;
        })
    }

    /// Puts the original lines back: chosen over both sides, or to be chosen again.
    pub fn put_original(&mut self, block: usize, is_chosen: bool, three: &ThreeWay) -> Edit {
        let text = Self::base_text(three, self.blocks[block].chunk);
        let state = match is_chosen {
            true => BlockState::Original,
            false => BlockState::Open,
        };
        self.replace_block(block, text, state)
    }

    /// Whether both sides of a conflict can be merged word by word.
    pub fn is_simple(&self, block: usize) -> bool {
        self.words[block].merge.is_some()
    }

    /// How many simple conflicts are still to choose.
    pub fn simple_count(&self) -> usize {
        let open = self.blocks.iter().enumerate();
        open.filter(|(block, b)| b.state == BlockState::Open && self.is_simple(*block))
            .count()
    }

    /// Puts both sides, word by word, in place of a simple conflict; none for the others.
    pub fn merge_simple(&mut self, block: usize) -> Option<Edit> {
        let text = self.words[block].merge.as_ref()?.text.clone();
        Some(self.replace_block(block, text, BlockState::Merged))
    }

    /// The same for every simple conflict still to choose, in one change.
    pub fn merge_every_simple(&mut self) -> Option<Edit> {
        self.gesture(|result| {
            for block in 0..result.blocks.len() {
                if result.blocks[block].state == BlockState::Open {
                    result.merge_simple(block);
                }
            }
        })
    }

    /// The bytes a side changed in its own lines of a conflict.
    pub fn side_words(&self, block: usize, side: Side) -> &[Range<usize>] {
        match side {
            Side::Left => &self.words[block].changed[0],
            Side::Right => &self.words[block].changed[1],
        }
    }

    /// The words of the result that a side brought to a conflict, as bytes of the result.
    pub fn result_words(&self, block: usize) -> Vec<Range<usize>> {
        let words = match self.blocks[block].state {
            BlockState::Taken(side) => self.side_words(block, side),
            BlockState::Merged => match &self.words[block].merge {
                Some(merge) => merge.added.as_slice(),
                None => &[],
            },
            BlockState::Open
            | BlockState::Both(_)
            | BlockState::Lines(_)
            | BlockState::Original
            | BlockState::Edited => &[],
        };
        let start = self.blocks[block].range.start;
        let moved = words.iter().map(|w| start + w.start..start + w.end);
        moved.collect()
    }

    /// Puts one side in place of every conflict still to choose, in one change.
    pub fn take_open(&mut self, side: Side, three: &ThreeWay) -> Option<Edit> {
        self.gesture(|result| {
            for block in 0..result.blocks.len() {
                if result.blocks[block].state == BlockState::Open {
                    result.take(block, side, three);
                }
            }
        })
    }

    /// Makes the result the whole file of one side: nothing of the other side is left.
    pub fn take_file(&mut self, side: Side, three: &ThreeWay) -> Option<Edit> {
        let lines = match side {
            Side::Left => &three.ours,
            Side::Right => &three.theirs,
        };
        self.gesture(|result| {
            let sides = result.change_sides.iter();
            let kept: Vec<bool> = sides.map(|from| *from == side).collect();
            let changes = result.changes.iter_mut().zip(kept);
            let conflicts = result.blocks.iter_mut().map(|block| (block, true));
            for (block, is_kept) in conflicts.chain(changes) {
                let chunk = &three.chunks[block.chunk];
                let rows = match side {
                    Side::Left => &chunk.ours,
                    Side::Right => &chunk.theirs,
                };
                let start = lines[..rows.start].concat().len();
                let before = (result.text[block.range.clone()].to_owned(), block.state);
                block.history.push(before);
                block.range = start..start + joined(lines, rows).len();
                block.state = match is_kept {
                    true => BlockState::Taken(side),
                    false => BlockState::Open,
                };
            }
            result.text = lines.concat();
        })
    }

    /// Changes several blocks at once; the edit covers them all, none when the text stays the same.
    fn gesture(&mut self, change: impl FnOnce(&mut Self)) -> Option<Edit> {
        let marked = |result: &Self| {
            let changes = result.changes.clone();
            (result.text.clone(), result.blocks.clone(), changes)
        };
        let before = marked(self);
        change(self);
        if self.text == before.0 {
            return None;
        }
        let (start, old_end, new_end) =
            narrowed(&before.0, &self.text, 0, before.0.len(), self.text.len());
        self.gestures.push(before);
        self.gestures.push(marked(self));
        Some(Edit {
            range: start..old_end,
            text: self.text[start..new_end].to_owned(),
        })
    }

    /// The conflicts and the changes merged by themselves, in the order of the text.
    fn every_block(&mut self) -> Vec<&mut Block> {
        let mut all: Vec<_> = self.blocks.iter_mut().chain(&mut self.changes).collect();
        all.sort_by_key(|block| block.chunk);
        all
    }

    fn replace_block(&mut self, block: usize, text: String, state: BlockState) -> Edit {
        self.replace_chunk(self.blocks[block].chunk, text, state)
    }

    fn replace_chunk(&mut self, chunk: usize, text: String, state: BlockState) -> Edit {
        let whole = std::mem::take(&mut self.text);
        let mut replaced = 0..0;
        let mut grown = 0;
        for block in self.every_block() {
            let range = block.range.clone();
            let moved = |at: usize| (at as isize + grown) as usize;
            if block.chunk == chunk {
                let before = whole[range.clone()].to_owned();
                // The same text leaves nothing to undo.
                if before != text {
                    block.history.push((before, block.state));
                }
                block.range = range.start..range.start + text.len();
                block.state = state;
                grown = text.len() as isize - range.len() as isize;
                replaced = range;
            } else {
                block.range = moved(range.start)..moved(range.end);
            }
        }
        self.text = whole;
        self.text.replace_range(replaced.clone(), &text);
        Edit {
            range: replaced,
            text,
        }
    }

    /// Follows a change typed in the result: bytes `start..old_end` became `start..new_end` of
    /// `after`, the whole text once changed.
    pub fn edited(&mut self, start: usize, old_end: usize, new_end: usize, after: &str) {
        let (start, old_end, new_end) = narrowed(&self.text, after, start, old_end, new_end);
        if start == old_end && start == new_end {
            self.text = after.to_owned();
            return;
        }
        // Undo or redo of a gesture on several blocks: each one is as it was.
        if let Some(marked) = self.gestures.iter().rfind(|(text, ..)| text == after) {
            (self.text, self.blocks, self.changes) = marked.clone();
            return;
        }
        let grown = new_end as isize - old_end as isize;
        let moved = |at: usize| (at as isize + grown) as usize;
        let inserted = start == old_end;
        // Where the first block the change touches now ends: the next ones it touches follow it.
        let mut taken_until: Option<usize> = None;
        let whole = std::mem::take(&mut self.text);
        for block in self.every_block() {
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
            let before = (whole[range.clone()].to_owned(), block.state);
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
