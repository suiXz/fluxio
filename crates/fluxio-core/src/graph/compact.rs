use std::collections::HashMap;
use std::ops::Range;

use super::layout::GraphBuilder;
use super::row::GraphRow;
use crate::commit::{Commit, CommitId};

/// Rows between two places to start drawing again from.
const BLOCK: usize = 256;
/// Stands for no parent.
const NONE: u32 = u32::MAX;
/// As a second parent: the commit has more than two, listed apart.
const MORE: u32 = u32::MAX - 1;
/// The uncommitted changes, above the first commit.
const WORKING: u32 = u32::MAX - 2;

/// The commits that keep the first lanes, and whether uncommitted changes sit on HEAD.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tips<'a> {
    pub head: Option<&'a CommitId>,
    /// A commit of the history, which goes before HEAD.
    pub pinned: Option<&'a CommitId>,
    pub working: bool,
}

/// The graph of a whole history, kept in a few numbers for each commit: the lines of a row are
/// worked out when they are asked for.
#[derive(Clone, Debug)]
pub struct Graph {
    parents: Parents,
    lanes: Vec<u32>,
    /// The state of the layout before each block of rows.
    marks: Vec<GraphBuilder<u32>>,
    working: Option<GraphRow>,
    width: usize,
}

impl Graph {
    /// `commits` come in display order, at the rows that `index` gives.
    pub fn new(commits: &[Commit], index: &HashMap<CommitId, usize>, tips: Tips) -> Self {
        let mut numbers = Numbers {
            index,
            missing: HashMap::new(),
        };
        let parents = Parents::new(commits, &mut numbers);
        let is_shown = tips.head.is_some_and(|id| index.contains_key(id));
        let head = tips.head.map(|id| numbers.of(id));
        let mut builder = match tips.pinned.map(|id| numbers.of(id)) {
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
        let mut marks = Vec::with_capacity(commits.len().div_ceil(BLOCK));
        let mut lanes = Vec::with_capacity(commits.len());
        for row in 0..commits.len() {
            if row.is_multiple_of(BLOCK) {
                marks.push(builder.clone());
            }
            let (lane, row_width) = builder.pass(&(row as u32), parents.of(row));
            lanes.push(lane as u32);
            width = width.max(row_width);
        }
        Self {
            parents,
            lanes,
            marks,
            working,
            width,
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
        let mut builder = self.marks[block].clone();
        for row in block * BLOCK..range.start {
            builder.pass(&(row as u32), self.parents.of(row));
        }
        (range.start..end)
            .map(|row| builder.push(&(row as u32), self.parents.of(row)))
            .collect()
    }
}

/// A number for each commit: its row, or one past the last row when the history lacks it.
struct Numbers<'a> {
    index: &'a HashMap<CommitId, usize>,
    missing: HashMap<CommitId, u32>,
}

impl Numbers<'_> {
    fn of(&mut self, id: &CommitId) -> u32 {
        if let Some(&row) = self.index.get(id) {
            return row as u32;
        }
        let next = (self.index.len() + self.missing.len()) as u32;
        *self.missing.entry(id.clone()).or_insert(next)
    }
}

/// The parents of each row, by number; nearly every commit has one or two.
#[derive(Clone, Debug)]
struct Parents {
    pairs: Vec<[u32; 2]>,
    more: HashMap<usize, Vec<u32>>,
}

impl Parents {
    fn new(commits: &[Commit], numbers: &mut Numbers) -> Self {
        let mut more = HashMap::new();
        let mut pair = |(row, commit): (usize, &Commit)| match commit.parents.as_slice() {
            [] => [NONE, NONE],
            [one] => [numbers.of(one), NONE],
            [one, two] => [numbers.of(one), numbers.of(two)],
            all => {
                more.insert(row, all.iter().map(|id| numbers.of(id)).collect());
                [NONE, MORE]
            }
        };
        let pairs = commits.iter().enumerate().map(&mut pair).collect();
        Self { pairs, more }
    }

    fn of(&self, row: usize) -> &[u32] {
        match &self.pairs[row] {
            [_, MORE] => &self.more[&row],
            [NONE, _] => &[],
            [one, NONE] => std::slice::from_ref(one),
            pair => pair,
        }
    }
}
