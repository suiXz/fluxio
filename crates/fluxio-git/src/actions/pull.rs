//! Brings the commits of the followed branch to the current one.

use std::sync::atomic::AtomicBool;

use super::{Git, GitFailure, GitProblem};
use crate::local_merges::Accepted;

/// How a pull brings the commits of the followed branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PullMode {
    /// Moves forward when it can, merges otherwise.
    #[default]
    Merge,
    FastForward,
    /// Replays the commits in a line: the merges go.
    Rebase,
    /// Replays the commits and makes the merges again.
    RebaseMerges,
}

impl PullMode {
    pub const ALL: [PullMode; 4] = [
        PullMode::Merge,
        PullMode::FastForward,
        PullMode::Rebase,
        PullMode::RebaseMerges,
    ];

    pub fn code(self) -> &'static str {
        match self {
            PullMode::Merge => "merge",
            PullMode::FastForward => "ff",
            PullMode::Rebase => "rebase",
            PullMode::RebaseMerges => "rebase-merges",
        }
    }

    fn option(self) -> Option<&'static str> {
        match self {
            PullMode::Merge | PullMode::FastForward => None,
            PullMode::Rebase => Some("--no-rebase-merges"),
            PullMode::RebaseMerges => Some("--rebase-merges=no-rebase-cousins"),
        }
    }

    pub fn rebases(self) -> bool {
        self.option().is_some()
    }

    pub fn from_code(code: &str) -> Option<PullMode> {
        PullMode::ALL.into_iter().find(|mode| mode.code() == code)
    }
}

impl Git {
    /// Brings the commits of `upstream` to the current branch; never stopped halfway.
    pub(super) fn bring(
        &self,
        branch: &str,
        upstream: &str,
        mode: PullMode,
        stash: bool,
        accepted: Accepted,
    ) -> Result<(), GitFailure> {
        // The branch may have changed during the fetch.
        if !self.is_on(branch) {
            return Err(GitProblem::OtherBranch.into());
        }
        let commit = format!("{upstream}^{{commit}}");
        if self.read(&["rev-parse", "--verify", &commit]).is_none() {
            return Err(GitProblem::UpstreamGone.into());
        }
        if self.leads(upstream, "HEAD") {
            return Ok(());
        }
        let args = match mode {
            PullMode::FastForward if !self.leads("HEAD", upstream) => {
                let has_merges = self.has_own_merges(upstream);
                return Err(GitProblem::Diverged { has_merges }.into());
            }
            PullMode::FastForward => vec!["merge", "--ff-only", upstream],
            // Whatever the user's settings: the button says what it does.
            PullMode::Merge => vec!["merge", "--ff", "--no-edit", upstream],
            PullMode::Rebase | PullMode::RebaseMerges => {
                let at_stake = self.at_stake(upstream, mode, accepted);
                if !at_stake.is_empty() {
                    return Err(GitProblem::MergesAtStake(Box::new(at_stake)).into());
                }
                let options = mode.option().into_iter();
                let options = options.chain(stash.then_some("--autostash"));
                ["rebase"]
                    .into_iter()
                    .chain(options)
                    .chain([upstream])
                    .collect()
            }
        };
        let head = self.read(&["rev-parse", "HEAD"]);
        let conflicts_before = !self.conflicts().is_empty();
        let Err(mut failure) =
            self.launch(self.command().args(args), None, &AtomicBool::new(false))
        else {
            return Ok(());
        };
        let conflicts = self.conflicts();
        if !conflicts_before && !conflicts.is_empty() {
            failure.done = true;
            failure.files = conflicts;
        } else if mode.rebases() && self.stays(branch, head) && self.has_changes() {
            // Git says it in the user's language; the files can be put aside.
            return Err(GitProblem::LocalChanges.into());
        }
        Err(failure)
    }
}
