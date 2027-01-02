use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::layout::GraphBuilder;
use super::row::GraphRow;
use crate::commit::CommitId;
use crate::history::{History, LAST_NUMBER};

/// Rows between two places to start drawing again from.
const BLOCK: usize = 256;
/// The uncommitted changes, above the first commit.
const WORKING: u32 = LAST_NUMBER;
/// A commit that nothing in the history comes from.
const APART: u32 = LAST_NUMBER + 1;
/// The same for the pinned commit.
const PINNED_APART: u32 = LAST_NUMBER + 2;

/// The commits that keep the first lanes, and whether uncommitted changes sit on HEAD.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tips<'a> {
    pub head: Option<&'a CommitId>,
    /// Goes before HEAD.
    pub pinned: Option<&'a CommitId>,
    pub working: bool,
    /// The branches merged in a commit are left out with their lines, when the history lacks them.
    pub folded: bool,
}

/// The graph of a whole history, kept in a few numbers for each commit: the lines of a row are
/// worked out when they are asked for.
#[derive(Clone, Debug)]
pub struct Graph {
    history: Arc<History>,
    lanes: Vec<u32>,
    /// The state of the layout before each block of rows.
    marks: Vec<GraphBuilder<u32>>,
    working: Option<GraphRow>,
    width: usize,
    folded: bool,
}

/// The parents that a commit has a line to.
fn drawn(history: &History, row: usize, folded: bool) -> Cow<'_, [u32]> {
    let parents = history.parents(row);
    let is_there = |parent: &u32| (*parent as usize) < history.len();
    match parents {
        [first, merged @ ..] if folded && !merged.iter().all(is_there) => {
            let merged = merged.iter().filter(|parent| is_there(parent));
            Cow::Owned([first].into_iter().chain(merged).copied().collect())
        }
        _ => Cow::Borrowed(parents),
    }
}

impl Graph {
    pub fn new(history: Arc<History>, tips: Tips) -> Self {
        let number = |id: &CommitId, apart| history.number_of(id).unwrap_or(apart);
        // HEAD may still be to come, further down.
        let is_shown = |id| history.is_partial() || history.row_of(id).is_some();
        let is_shown = tips.head.is_some_and(is_shown);
        let head = tips.head.map(|id| number(id, APART));
        let pinned_apart = match tips.pinned == tips.head {
            true => APART,
            false => PINNED_APART,
        };
        let mut builder = match tips.pinned.map(|id| number(id, pinned_apart)) {
            Some(pinned) => GraphBuilder::pinned(&pinned, head.as_ref()),
            None => GraphBuilder::new(head.as_ref()),
        };
        // Laid out first, on HEAD's commit: it takes the lane kept for HEAD.
        let working = tips.working.then(|| {
            let parent = head.as_ref().filter(|_| is_shown);
            builder.push(
                &WORKING,
                parent.map(std::slice::from_ref).unwrap_or_default(),
            )
        });
        let mut width = working.as_ref().map_or(0, GraphRow::width);
        let mut marks = Vec::with_capacity(history.len().div_ceil(BLOCK));
        let mut lanes = Vec::with_capacity(history.len());
        for row in 0..history.len() {
            if row.is_multiple_of(BLOCK) {
                marks.push(builder.clone());
            }
            let (lane, row_width) = builder.pass(&(row as u32), &drawn(&history, row, tips.folded));
            lanes.push(lane as u32);
            width = width.max(row_width);
        }
        Self {
            history,
            lanes,
            marks,
            working,
            width,
            folded: tips.folded,
        }
    }

    pub fn len(&self) -> usize {
        self.lanes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// How many lanes the widest row takes.
    pub fn width(&self) -> usize {
        self.width
    }

    /// The lane of the commit in this row.
    pub fn lane(&self, row: usize) -> usize {
        self.lanes[row] as usize
    }

    /// The row of the uncommitted changes, which `len` does not count.
    pub fn working(&self) -> Option<&GraphRow> {
        self.working.as_ref()
    }

    /// These rows with their lines; the ones past the end are left out.
    pub fn rows(&self, range: Range<usize>) -> Vec<GraphRow> {
        let end = range.end.min(self.len());
        if range.start >= end {
            return Vec::new();
        }
        let block = range.start / BLOCK;
        let parents = |row| drawn(&self.history, row, self.folded);
        let mut builder = self.marks[block].clone();
        for row in block * BLOCK..range.start {
            builder.pass(&(row as u32), &parents(row));
        }
        (range.start..end)
            .map(|row| builder.push(&(row as u32), &parents(row)))
            .collect()
    }
}
