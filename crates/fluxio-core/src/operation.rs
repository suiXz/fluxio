use crate::commit::CommitId;

/// What git stopped in the middle of, for the user to resolve conflicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub kind: OperationKind,
    /// For a rebase: the commit being replayed, counted from 1, and how many there are.
    pub step: Option<(usize, usize)>,
    /// For a cherry-pick or a revert: the commit being applied.
    pub commit: Option<CommitId>,
    /// Why git stopped, when it is not for a conflict.
    pub stopped: Option<Stop>,
}

/// A stop asked for by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A rebase stopped on this commit for the user to change it.
    Edit(CommitId),
}
