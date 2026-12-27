//! Every file of a merge that is or was in conflict, and the ones chosen together.

use std::collections::HashSet;

use fluxio_core::{ConflictFile, ConflictShape};
use fluxio_git::actions::GitStage;
use fluxio_git::unresolve::{Outcome, Resolved};

use super::merge_result::{MergeResult, Side};

/// What a side did to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
}

/// What is left to do in a file, or what became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// Conflicts to choose one by one, and how many are simple.
    Text {
        conflicts: usize,
        simple: usize,
    },
    /// Only a whole version can be kept.
    Whole,
    /// The version of a side was kept.
    Taken(Side),
    Deleted,
    /// Resolved with something else than one version.
    Own,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub state: RowState,
    /// Left, then right; nothing is known of them once the file is resolved.
    pub changes: Option<[Change; 2]>,
    /// The commits of a submodule, left then right: its versions are not files.
    pub commits: Option<[Option<String>; 2]>,
}

impl Row {
    pub fn new(file: &ConflictFile, is_submodule: bool) -> Self {
        let [base, ours, theirs] = &file.versions;
        let change = |version: &Option<String>| match (base, version) {
            (_, None) => Change::Deleted,
            (None, Some(_)) => Change::Added,
            (Some(_), Some(_)) => Change::Modified,
        };
        let (left, right) = match file.left_is_ours {
            true => (ours, theirs),
            false => (theirs, ours),
        };
        let state = match &file.shape {
            ConflictShape::Text(three) => {
                let result = MergeResult::new(three);
                RowState::Text {
                    conflicts: result.blocks().len(),
                    simple: result.simple_count(),
                }
            }
            ConflictShape::Deleted { .. } | ConflictShape::Binary => RowState::Whole,
        };
        Self {
            path: file.path.clone(),
            state,
            changes: Some([change(left), change(right)]),
            commits: is_submodule.then(|| [left.clone(), right.clone()]),
        }
    }

    pub fn resolved(file: Resolved, left_is_ours: bool) -> Self {
        let state = match file.outcome {
            Outcome::Deleted => RowState::Deleted,
            Outcome::Own => RowState::Own,
            Outcome::Kept(stage) => RowState::Taken(side_of(stage, left_is_ours)),
        };
        Self {
            path: file.path,
            state,
            changes: None,
            commits: None,
        }
    }

    pub fn is_resolved(&self) -> bool {
        !matches!(self.state, RowState::Text { .. } | RowState::Whole)
    }

    /// Whether the file can be chosen with others: a submodule takes its side alone.
    fn joins(&self) -> bool {
        !self.is_resolved() && self.commits.is_none()
    }

    /// Whether this side deleted the file.
    pub fn is_deleted_by(&self, side: Side) -> bool {
        let changes = self.changes.unwrap_or([Change::Modified; 2]);
        changes[index_of(side)] == Change::Deleted
    }
}

pub fn index_of(side: Side) -> usize {
    match side {
        Side::Left => 0,
        Side::Right => 1,
    }
}

/// What git calls the version of a side.
pub fn stage_of(side: Side, left_is_ours: bool) -> GitStage {
    match (side == Side::Left) == left_is_ours {
        true => GitStage::Ours,
        false => GitStage::Theirs,
    }
}

fn side_of(stage: GitStage, left_is_ours: bool) -> Side {
    match (stage == GitStage::Ours) == left_is_ours {
        true => Side::Left,
        false => Side::Right,
    }
}

/// The files left to resolve and the resolved ones together, by path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConflictList {
    rows: Vec<Row>,
    /// The files whose simple conflicts are resolved as soon as they open.
    prepared: HashSet<String>,
    chosen: HashSet<String>,
    /// Where a range starts: the last file chosen by itself.
    anchor: Option<String>,
}

impl ConflictList {
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Takes what was just read; what was chosen stays, except in the files now resolved.
    pub fn read_again(&mut self, mut rows: Vec<Row>) {
        rows.sort_by(|a, b| a.path.cmp(&b.path));
        self.rows = rows;
        let left = self.rows.iter().filter(|row| !row.is_resolved());
        let left: HashSet<&str> = left.map(|row| row.path.as_str()).collect();
        self.prepared.retain(|path| left.contains(path.as_str()));
        self.chosen.retain(|path| left.contains(path.as_str()));
    }

    /// The files still in conflict.
    pub fn left(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| !row.is_resolved())
    }

    /// The simple conflicts not prepared yet, in every file.
    pub fn simple_count(&self) -> usize {
        self.left().map(|row| self.simple_in(row)).sum()
    }

    fn simple_in(&self, row: &Row) -> usize {
        match row.state {
            RowState::Text { simple, .. } if !self.is_prepared(&row.path) => simple,
            _ => 0,
        }
    }

    /// Resolves the simple conflicts of each file for when it opens; nothing is saved.
    pub fn prepare_simple(&mut self) {
        let ready = self.left().filter(|row| self.simple_in(row) > 0);
        let ready: Vec<String> = ready.map(|row| row.path.clone()).collect();
        self.prepared.extend(ready);
    }

    pub fn is_prepared(&self, path: &str) -> bool {
        self.prepared.contains(path)
    }

    pub fn is_chosen(&self, path: &str) -> bool {
        self.chosen.contains(path)
    }

    /// The chosen files, in their order.
    pub fn chosen(&self) -> Vec<&Row> {
        self.left()
            .filter(|row| self.is_chosen(&row.path))
            .collect()
    }

    /// Chooses a file alone.
    pub fn choose(&mut self, path: &str) {
        if self.can_join(path) {
            self.chosen = HashSet::from([path.to_owned()]);
            self.anchor = Some(path.to_owned());
        }
    }

    /// Adds a file to the chosen ones, or takes it out.
    pub fn toggle(&mut self, path: &str) {
        if !self.can_join(path) {
            return;
        }
        if !self.chosen.remove(path) {
            self.chosen.insert(path.to_owned());
        }
        self.anchor = Some(path.to_owned());
    }

    /// Chooses the files from the last one chosen by itself to this one.
    pub fn extend_to(&mut self, path: &str) {
        let place = |path: &str| self.rows.iter().position(|row| row.path == path);
        let start = self.anchor.as_deref().and_then(place);
        let (Some(start), Some(end)) = (start, place(path)) else {
            return self.choose(path);
        };
        let range = &self.rows[start.min(end)..=start.max(end)];
        let joined = range.iter().filter(|row| row.joins());
        self.chosen = joined.map(|row| row.path.clone()).collect();
    }

    pub fn choose_none(&mut self) {
        self.chosen.clear();
    }

    fn can_join(&self, path: &str) -> bool {
        self.rows.iter().any(|row| row.path == path && row.joins())
    }
}
