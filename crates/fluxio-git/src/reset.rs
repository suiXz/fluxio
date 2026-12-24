//! Puts the current branch on another commit, keeping what it takes to undo it.

use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use crate::actions::{Git, GitAction, GitFailure, GitProblem};

/// What becomes of the changes of the commits that leave the branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    /// Kept, staged.
    Soft,
    /// Kept, not staged.
    Mixed,
    /// Taken out of the files; refused when an uncommitted change would be lost.
    Keep,
}

impl ResetMode {
    pub const ALL: [ResetMode; 3] = [ResetMode::Soft, ResetMode::Mixed, ResetMode::Keep];

    /// The option of `git reset`.
    pub fn flag(self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Keep => "--keep",
        }
    }
}

/// What was there before an action, for its undo: objects git keeps for a while, on no branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Tree of the index before the action; none when git cannot write it.
    pub index: Option<String>,
    /// Tree of the index right after it.
    pub index_after: Option<String>,
}

impl Kept {
    /// Whether a reset can be undone: the staged files are lost without the index.
    pub fn undoes(&self, mode: ResetMode) -> bool {
        mode != ResetMode::Mixed || (self.index.is_some() && self.index_after.is_some())
    }
}

impl Git {
    /// Runs an action, and gives what its undo needs.
    pub fn run_keeping(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<Kept, GitFailure> {
        let mut kept = Kept::default();
        let resets = matches!(action, GitAction::ResetBranch { .. });
        if resets {
            kept.index = self.index_tree();
        }
        self.run_until(action, cancelled)?;
        if resets {
            kept.index_after = self.index_tree();
        }
        Ok(kept)
    }

    /// Writes the index as a tree, which changes neither the index nor the files.
    fn index_tree(&self) -> Option<String> {
        self.read(&["write-tree"])
    }

    /// Brings the branch back from `from` to `to`, with the index it had.
    pub(crate) fn undo_reset(
        &self,
        [from, to]: [&CommitId; 2],
        mode: ResetMode,
        kept: &Kept,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let same_index = kept.index_after.is_some() && kept.index_after == self.index_tree();
        // Files staged since would be lost with the old index.
        if mode == ResetMode::Mixed && !same_index {
            return Err(GitProblem::IndexChanged.into());
        }
        let flag = match mode {
            ResetMode::Soft | ResetMode::Mixed => "--soft",
            ResetMode::Keep => "--keep",
        };
        if from != to {
            self.step(&["reset", flag, to.as_str()], cancelled)?;
        }
        if let Some(index) = kept.index.as_deref()
            && same_index
            && mode != ResetMode::Soft
        {
            self.step(&["read-tree", index], cancelled)?;
            // Only sizes and dates: files that differ are not a failure.
            let _ = self.step(&["update-index", "-q", "--refresh"], cancelled);
        }
        Ok(())
    }

    fn step(&self, args: &[&str], cancelled: &AtomicBool) -> Result<(), GitFailure> {
        self.launch_output(self.command().args(args), None, cancelled, false)
            .map(drop)
    }
}
