//! Several commits chosen together in the graph.

use std::collections::HashSet;

use fluxio_core::CommitId;

use super::snapshot::RepoSnapshot;

/// The commits chosen with the current one, which the view keeps. Empty while it is alone.
/// Kept by id, to hold when the graph is read again. Stashes are only selected alone.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    commits: HashSet<CommitId>,
    /// Where a range starts: the last commit chosen by itself.
    anchor: Option<CommitId>,
}

impl Selection {
    /// Whether the current commit is one of several.
    pub fn holds(&self, current: &CommitId) -> bool {
        self.commits.contains(current)
    }

    /// Rows of the commits, in the order of the graph.
    pub fn rows(&self, snapshot: &RepoSnapshot) -> Vec<usize> {
        let rows = self.commits.iter().filter_map(|id| snapshot.row_of(id));
        let mut rows: Vec<usize> = rows.collect();
        rows.sort_unstable();
        rows
    }

    /// Adds a commit or takes it out; gives the row that becomes the current one.
    pub fn toggle(
        &mut self,
        snapshot: &RepoSnapshot,
        current: Option<usize>,
        row: usize,
    ) -> Option<usize> {
        if snapshot.is_stash(row) {
            return None;
        }
        let Some(current) = current.filter(|current| !snapshot.is_stash(*current)) else {
            self.clear();
            return Some(row);
        };
        let mut rows = self.rows_with(snapshot, current);
        let next = match rows.binary_search(&row) {
            Err(at) => {
                rows.insert(at, row);
                row
            }
            // One commit stays selected.
            Ok(_) if rows.len() == 1 => return None,
            Ok(at) => {
                rows.remove(at);
                match row == current {
                    true => nearest(&rows, row)?,
                    false => current,
                }
            }
        };
        self.keep(snapshot, &rows, next);
        Some(next)
    }

    /// Takes the commits from the last one chosen by itself to `row`.
    pub fn extend_to(
        &mut self,
        snapshot: &RepoSnapshot,
        current: Option<usize>,
        row: usize,
    ) -> Option<usize> {
        if snapshot.is_stash(row) {
            return None;
        }
        let Some(start) = self.start(snapshot, current) else {
            self.clear();
            return Some(row);
        };
        self.keep(snapshot, &range(snapshot, start, row), start);
        Some(row)
    }

    /// One row further from the start of the range, or one less when it comes back to it.
    pub fn step(
        &mut self,
        snapshot: &RepoSnapshot,
        current: Option<usize>,
        down: bool,
    ) -> Option<usize> {
        let current = current?;
        let start = self.start(snapshot, Some(current))?;
        let mut rows = self.rows_with(snapshot, current);
        let comes_back = if down {
            current < start
        } else {
            current > start
        };
        let next = if comes_back {
            rows.retain(|row| *row != current);
            match down {
                true => rows.iter().find(|row| **row > current).copied()?,
                false => rows.iter().rfind(|row| **row < current).copied()?,
            }
        } else {
            let next = match down {
                true => (current + 1..snapshot.commits.len()).find(|row| !snapshot.is_stash(*row)),
                false => (0..current).rfind(|row| !snapshot.is_stash(*row)),
            }?;
            if let Err(at) = rows.binary_search(&next) {
                rows.insert(at, next);
            }
            next
        };
        self.keep(snapshot, &rows, start);
        Some(next)
    }

    /// Forgets the commits that are not in the graph any more.
    pub fn retain_shown(&mut self, snapshot: &RepoSnapshot) {
        self.commits.retain(|id| snapshot.row_of(id).is_some());
        if self.commits.len() < 2 {
            self.commits.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn rows_with(&self, snapshot: &RepoSnapshot, current: usize) -> Vec<usize> {
        match self.holds(&snapshot.commits[current].id) {
            true => self.rows(snapshot),
            false => vec![current],
        }
    }

    fn start(&self, snapshot: &RepoSnapshot, current: Option<usize>) -> Option<usize> {
        let current = current?;
        let anchor = self.anchor.as_ref();
        let anchor = anchor.filter(|_| self.holds(&snapshot.commits[current].id));
        let start = anchor.and_then(|id| snapshot.row_of(id));
        let start = start.unwrap_or(current);
        (!snapshot.is_stash(start)).then_some(start)
    }

    fn keep(&mut self, snapshot: &RepoSnapshot, rows: &[usize], anchor: usize) {
        let id = |row: usize| snapshot.commits[row].id.clone();
        self.commits = match rows.len() {
            0 | 1 => HashSet::new(),
            _ => rows.iter().map(|row| id(*row)).collect(),
        };
        self.anchor = Some(id(anchor));
    }
}

fn nearest(rows: &[usize], from: usize) -> Option<usize> {
    rows.iter().copied().min_by_key(|row| row.abs_diff(from))
}

/// The commits that link two of them by first parent, without the ones of the other branches in
/// between; every row when none of the two leads to the other.
fn range(snapshot: &RepoSnapshot, one: usize, other: usize) -> Vec<usize> {
    let (newest, oldest) = (one.min(other), one.max(other));
    let mut branch = vec![newest];
    let mut row = newest;
    while row < oldest {
        let parent = snapshot.commits[row].parents.first();
        let Some(parent) = parent.and_then(|id| snapshot.row_of(id)) else {
            break;
        };
        // Parents come after their children: this always ends.
        branch.push(parent);
        row = parent;
    }
    if row == oldest {
        return branch;
    }
    let rows = newest..=oldest;
    rows.filter(|row| !snapshot.is_stash(*row)).collect()
}
