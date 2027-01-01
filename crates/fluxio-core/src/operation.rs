use crate::commit::CommitId;
use crate::gitflow::FlowProgress;

/// What git stopped in the middle of, for the user to resolve conflicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Merge,
    /// The changes of a branch, gathered to be a single commit.
    Squash,
    Rebase,
    CherryPick,
    Revert,
    /// The commits of a patch, made one after the other.
    Patch,
    /// The end of a branch of GitFlow, which takes several merges.
    Flow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub kind: OperationKind,
    /// For a rebase: the commit being replayed, counted from 1, and how many there are.
    pub step: Option<(usize, usize)>,
    /// For a cherry-pick or a revert: the commit being applied. For a squash: the top of the
    /// branch. For a rebase: the merge being made again, if it is one.
    pub commit: Option<CommitId>,
    /// For several commits cherry-picked or reverted at once: how far git is.
    pub series: Option<Series>,
    /// Why git stopped, when it is not for a conflict.
    pub stopped: Option<Stop>,
    /// For the end of a branch of GitFlow: the step it is on.
    pub flow: Option<FlowProgress>,
}

/// Commits around the one a series of cherry-picks or reverts is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Series {
    /// Commits made since the start.
    pub done: usize,
    /// Commits still to apply after the current one.
    pub left: usize,
}

/// A stop that is not a conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A rebase stopped on this commit for the user to change it.
    Edit(CommitId),
    /// A series waits between two commits: the user made the last one by hand. Or the end of a
    /// branch waits between two of its steps.
    Between,
    /// A series could not apply this commit, for a changed file in the way. Git would pass over
    /// it without a word when asked to go on.
    Blocked(CommitId),
}
