//! Joins a branch as a single commit: git gathers the changes, then the commit is made.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, OperationKind};

use super::{Git, GitAction, GitFailure, GitProblem};

/// Written by git until the commit is made.
const LEFT: &str = "SQUASH_MSG";
/// The commit joined, then the message chosen for the result; ours, git knows nothing of it.
const CHOSEN: &str = "FLUXIO_SQUASH_MSG";

/// The top of the branch whose changes wait for their commit, as git wrote it.
pub(crate) fn joined(git_dir: &Path) -> Option<CommitId> {
    let text = std::fs::read(git_dir.join(LEFT)).ok()?;
    let text = String::from_utf8_lossy(&text);
    let id = text.lines().find_map(|line| line.strip_prefix("commit "))?;
    let id = id.split_whitespace().next()?;
    let is_id = id.len() >= 40 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_id.then(|| CommitId::new(id))
}

/// The message chosen for the changes that wait, if it was for them.
fn chosen(git_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(git_dir.join(CHOSEN)).ok()?;
    let (id, message) = text.split_once('\n')?;
    (id == joined(git_dir)?.as_str()).then(|| message.to_owned())
}

impl Git {
    /// Gathers what `commit` brings, then commits it with `message`.
    pub(crate) fn squash(
        &self,
        action: &GitAction,
        commit: &CommitId,
        message: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        // Git would put them in the same commit without a word.
        if self.has_staged() {
            return Err(GitProblem::StagedChanges.into());
        }
        let conflicts_before = !self.conflicts().is_empty();
        let gathered = self.launch(self.command().args(action.args()), None, cancelled);
        let Some(git_dir) = self.git_dir() else {
            return gathered;
        };
        // Kept for the commit made later, once the conflicts are resolved.
        if joined(&git_dir).as_ref() == Some(commit) {
            let text = format!("{commit}\n{message}");
            let _ = std::fs::write(git_dir.join(CHOSEN), text);
        }
        if let Err(failure) = gathered {
            return Err(self.with_what_is_left(action, failure, conflicts_before));
        }
        if !self.has_staged() {
            forget(&git_dir);
            return Err(GitProblem::NothingToMerge.into());
        }
        self.end_squash(cancelled)
    }

    /// Commits the changes gathered, with the message chosen when they were.
    pub(crate) fn end_squash(&self, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let git_dir = self.git_dir();
        let message = git_dir.as_deref().and_then(chosen);
        let mut command = self.command();
        command.arg("commit");
        if self.env.without_hooks {
            command.arg("--no-verify");
        }
        if message.is_some() {
            command.arg("--file=-");
        }
        self.launch(&mut command, message.map(String::into_bytes), cancelled)?;
        if let Some(git_dir) = git_dir {
            let _ = std::fs::remove_file(git_dir.join(CHOSEN));
        }
        Ok(())
    }

    /// Puts everything back as it was before the changes were gathered.
    pub(crate) fn abort_squash(&self, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let abort = GitAction::Abort(OperationKind::Squash);
        self.launch(self.command().args(abort.args()), None, cancelled)?;
        if let Some(git_dir) = self.git_dir() {
            forget(&git_dir);
        }
        Ok(())
    }

    /// Whether changes gathered from a branch wait for their commit.
    pub(crate) fn is_squashing(&self, git_dir: &Path) -> bool {
        joined(git_dir).is_some() && self.has_staged()
    }

    /// Whether the index is not what the last commit holds.
    fn has_staged(&self) -> bool {
        self.read(&["diff", "--cached", "--quiet"]).is_none()
    }

    pub(crate) fn git_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from(
            self.read(&["rev-parse", "--absolute-git-dir"])?,
        ))
    }
}

fn forget(git_dir: &Path) {
    for name in [LEFT, CHOSEN] {
        let _ = std::fs::remove_file(git_dir.join(name));
    }
}
