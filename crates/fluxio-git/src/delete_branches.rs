//! Deletes several branches, and brings them back: one that cannot be leaves the others go.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use fluxio_core::CommitId;

use crate::actions::{Git, GitAction, GitFailure};
use crate::reset::Followed;

/// Where a branch is deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// In the repository, with what it follows once that is known.
    Here { upstream: Option<Followed> },
    /// On this remote.
    There { remote: String },
}

/// A branch to delete, or to bring back, on the commit it was shown on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchAt {
    pub name: String,
    pub at: CommitId,
    pub place: Place,
}

/// A branch that git would not delete, and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotDeleted {
    pub branch: BranchAt,
    pub failure: GitFailure,
}

impl BranchAt {
    /// As it is shown: `origin/main` when it is on a remote.
    pub fn shown(&self) -> String {
        match &self.place {
            Place::Here { .. } => self.name.clone(),
            Place::There { remote } => format!("{remote}/{}", self.name),
        }
    }

    fn deletion(&self) -> GitAction {
        match &self.place {
            Place::Here { .. } => GitAction::Delete {
                branch: self.name.clone(),
                at: self.at.clone(),
            },
            Place::There { remote } => GitAction::DeleteRemoteBranch {
                name: self.name.clone(),
                remote: remote.clone(),
                expected: self.at.clone(),
            },
        }
    }

    fn return_of(&self) -> GitAction {
        match &self.place {
            Place::Here { upstream } => GitAction::RestoreBranch {
                branch: self.name.clone(),
                at: self.at.clone(),
                upstream: upstream.clone(),
            },
            Place::There { remote } => GitAction::RestoreRemoteBranch {
                name: self.name.clone(),
                remote: remote.clone(),
                at: self.at.clone(),
            },
        }
    }

    fn full_name(&self) -> String {
        match &self.place {
            Place::Here { .. } => format!("refs/heads/{}", self.name),
            Place::There { remote } => format!("refs/remotes/{remote}/{}", self.name),
        }
    }
}

impl Git {
    /// The branches deleted, then the others. A branch stays here when the one of the same name
    /// asked before it could not leave its remote. Fails only when none could be deleted.
    pub(crate) fn delete_branches(
        &self,
        branches: &[BranchAt],
        cancelled: &AtomicBool,
    ) -> Result<(Vec<BranchAt>, Vec<NotDeleted>), GitFailure> {
        let (mut gone, mut kept): (Vec<BranchAt>, Vec<NotDeleted>) = Default::default();
        let mut stays = HashSet::new();
        for branch in branches {
            let is_here = matches!(branch.place, Place::Here { .. });
            if cancelled.load(Ordering::Relaxed) || (is_here && stays.contains(&branch.name)) {
                continue;
            }
            let upstream = is_here.then(|| self.followed_by(&branch.name)).flatten();
            match self.run_until(&branch.deletion(), cancelled) {
                Ok(()) => gone.push(BranchAt {
                    place: match &branch.place {
                        Place::Here { .. } => Place::Here { upstream },
                        there => there.clone(),
                    },
                    ..branch.clone()
                }),
                Err(failure) => {
                    stays.insert(&branch.name);
                    kept.push(NotDeleted {
                        branch: branch.clone(),
                        failure,
                    });
                }
            }
        }
        match kept.first() {
            Some(first) if gone.is_empty() => Err(first.failure.clone()),
            _ => Ok((gone, kept)),
        }
    }

    /// Brings back every branch that can be; tells of the first that cannot.
    pub(crate) fn restore_branches(
        &self,
        branches: &[BranchAt],
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let mut failed = None;
        for branch in branches {
            // Back from an earlier try that did not bring them all.
            let there = self.read(&["rev-parse", "--verify", "--quiet", &branch.full_name()]);
            if there.as_deref() == Some(branch.at.as_str()) {
                continue;
            }
            let done = self.run_until(&branch.return_of(), cancelled);
            failed = failed.or(done.err());
        }
        failed.map_or(Ok(()), Err)
    }
}
