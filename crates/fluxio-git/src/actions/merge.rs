//! How a merge joins the branches.

use fluxio_core::CommitId;

use super::Git;

/// How a merge started from the graph joins the branches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MergeMode {
    /// Moves forward when it can, makes a merge commit otherwise.
    #[default]
    Auto,
    /// Always makes a merge commit.
    NoFastForward,
    /// Only moves forward; refused when the branches have diverged.
    FastForwardOnly,
    /// Gathers the changes in a single commit; git does not see the branch as merged.
    Squash,
}

impl MergeMode {
    pub const ALL: [MergeMode; 4] = [
        MergeMode::Auto,
        MergeMode::NoFastForward,
        MergeMode::FastForwardOnly,
        MergeMode::Squash,
    ];

    pub fn code(self) -> &'static str {
        match self {
            MergeMode::Auto => "auto",
            MergeMode::NoFastForward => "no-ff",
            MergeMode::FastForwardOnly => "ff-only",
            MergeMode::Squash => "squash",
        }
    }

    pub fn from_code(code: &str) -> Option<MergeMode> {
        MergeMode::ALL.into_iter().find(|mode| mode.code() == code)
    }

    pub(super) fn flag(self) -> &'static str {
        match self {
            MergeMode::Auto => "--ff",
            MergeMode::NoFastForward => "--no-ff",
            MergeMode::FastForwardOnly => "--ff-only",
            MergeMode::Squash => "--squash",
        }
    }
}

impl Git {
    /// Whether the current branch and a commit are on one line: one is before the other.
    pub(super) fn is_in_line(&self, commit: &CommitId) -> bool {
        self.leads(commit.as_str(), "HEAD") || self.leads("HEAD", commit.as_str())
    }

    /// Whether `to` is `from`, or comes after it.
    pub(super) fn leads(&self, from: &str, to: &str) -> bool {
        self.read(&["merge-base", "--is-ancestor", from, to])
            .is_some()
    }
}
