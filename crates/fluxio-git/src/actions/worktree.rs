//! Adds, locks and removes worktrees.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_core::CommitId;

use super::push::short_ref;
use super::{Git, GitAction, GitFailure, GitProblem};

/// What a new worktree checks out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeTarget {
    /// A local branch no other worktree has.
    Branch(String),
    NewBranch {
        name: String,
        at: CommitId,
    },
    /// A new local branch that follows a remote one.
    Track {
        name: String,
        remote_ref: String,
    },
    Detached(CommitId),
}

impl Git {
    /// Adds, locks or removes the worktree in `path`, once Fluxio has checked what git says badly.
    pub(super) fn worktree(
        &self,
        action: &GitAction,
        path: &Path,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        self.check_worktree(action, path)?;
        let mut command = self.command();
        command
            .args(action.args())
            .arg(path)
            .args(worktree_tail(action));
        let mut result = self.launch(&mut command, None, cancelled);
        if let Err(failure) = &mut result {
            failure.files.clear();
        }
        result
    }

    /// Refuses before git does, whatever its language, what would fail or lose work.
    fn check_worktree(&self, action: &GitAction, path: &Path) -> Result<(), GitFailure> {
        if !path.is_absolute() {
            return Err(GitProblem::RelativePath(path.to_path_buf()).into());
        }
        let listed = self.listed_worktrees();
        let same = |other: &Path| same_folder(other, path);
        match action {
            GitAction::AddWorktree { target, .. } => {
                let full =
                    std::fs::read_dir(path).map_or(path.exists(), |mut f| f.next().is_some());
                if full {
                    return Err(GitProblem::FolderNotEmpty(path.to_path_buf()).into());
                }
                if let WorktreeTarget::Branch(branch) = target
                    && let Some(other) = listed.iter().find(|w| w.branch.as_deref() == Some(branch))
                {
                    return Err(GitProblem::BranchInOtherWorktree(other.path.clone()).into());
                }
            }
            GitAction::RemoveWorktree { force, locked, .. } => {
                let Some(worktree) = listed.iter().find(|w| same(&w.path)) else {
                    return Err(GitProblem::NoSuchWorktree(path.to_path_buf()).into());
                };
                if let Some(reason) = &worktree.lock
                    && !locked
                {
                    return Err(GitProblem::WorktreeLocked(reason.clone()).into());
                }
                if !force && !locked && path.exists() && self.worktree_changed(path) {
                    return Err(GitProblem::WorktreeDirty.into());
                }
            }
            GitAction::LockWorktree { .. } | GitAction::UnlockWorktree { .. }
                if !listed.iter().any(|w| same(&w.path)) =>
            {
                return Err(GitProblem::NoSuchWorktree(path.to_path_buf()).into());
            }
            _ => {}
        }
        Ok(())
    }

    /// The worktrees as git lists them.
    /// Refuses a branch that another worktree has checked out: git could not move it here.
    pub(crate) fn check_not_elsewhere(&self, branches: &[&str]) -> Result<(), GitFailure> {
        let here = self.read(&["rev-parse", "--show-toplevel"]);
        let here = PathBuf::from(here.unwrap_or_default());
        let listed = self.listed_worktrees();
        let mut others = listed.iter().filter(|w| !same_folder(&w.path, &here));
        let holds =
            |branch: &Option<String>| branch.as_deref().is_some_and(|b| branches.contains(&b));
        match others.find(|worktree| holds(&worktree.branch)) {
            Some(other) => Err(GitProblem::BranchInOtherWorktree(other.path.clone()).into()),
            None => Ok(()),
        }
    }

    fn listed_worktrees(&self) -> Vec<ListedWorktree> {
        let said = self.read(&["worktree", "list", "--porcelain", "-z"]);
        parse_worktree_list(&said.unwrap_or_default())
    }

    /// Whether a worktree has changed, staged or new files.
    fn worktree_changed(&self, path: &Path) -> bool {
        let mut command = self.command();
        command
            .current_dir(path)
            .args(["status", "--porcelain", "--ignore-submodules"]);
        let output = command.output();
        output.map_or(true, |output| {
            !output.status.success() || !output.stdout.is_empty()
        })
    }
}

/// What comes after the folder of a new worktree: the branch or the commit to check out.
fn worktree_tail(action: &GitAction) -> Vec<&str> {
    match action {
        GitAction::AddWorktree { target, .. } => match target {
            WorktreeTarget::Branch(name) => vec![name],
            WorktreeTarget::NewBranch { at, .. } | WorktreeTarget::Detached(at) => {
                vec![at.as_str()]
            }
            WorktreeTarget::Track { remote_ref, .. } => vec![remote_ref],
        },
        _ => Vec::new(),
    }
}

/// A worktree as `git worktree list --porcelain` gives it.
#[derive(Debug, Default, PartialEq, Eq)]
struct ListedWorktree {
    path: PathBuf,
    branch: Option<String>,
    lock: Option<String>,
}

/// Reads `git worktree list --porcelain -z`: fields ended by NUL, worktrees by an empty field.
fn parse_worktree_list(said: &str) -> Vec<ListedWorktree> {
    let mut list = Vec::new();
    let mut current: Option<ListedWorktree> = None;
    for field in said.split('\0') {
        let (key, value) = field.split_once(' ').unwrap_or((field, ""));
        match key {
            "worktree" => {
                list.extend(current.take());
                current = Some(ListedWorktree {
                    path: crate::host::native(Path::new(value)),
                    ..Default::default()
                });
            }
            "branch" => {
                if let Some(worktree) = &mut current {
                    worktree.branch = Some(short_ref(value).to_owned());
                }
            }
            "locked" => {
                if let Some(worktree) = &mut current {
                    worktree.lock = Some(value.to_owned());
                }
            }
            _ => {}
        }
    }
    list.extend(current);
    list
}

/// Whether two paths name the same folder, links and `..` resolved when it exists.
fn same_folder(a: &Path, b: &Path) -> bool {
    let resolved =
        |path: &Path| crate::host::canonical(path).unwrap_or_else(|_| path.to_path_buf());
    a == b || resolved(a) == resolved(b)
}
