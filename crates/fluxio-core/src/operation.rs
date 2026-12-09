/// What git stopped in the middle of, for the user to resolve conflicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationKind {
    Merge,
    Rebase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operation {
    pub kind: OperationKind,
    /// For a rebase: the commit being replayed, counted from 1, and how many there are.
    pub step: Option<(usize, usize)>,
}
