//! Replays commits on another one, as they are or as a plan says.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, RebasePlan};

use super::{Git, GitAction, GitFailure, GitProblem};
use crate::rebase::shell_quote;

/// Folder of the git directory where an interactive rebase keeps its plan and messages.
const REBASE_FILES: &str = "fluxio-rebase";

impl Git {
    /// Starts a rebase; an interactive one gets its plan through `GIT_SEQUENCE_EDITOR`.
    pub(super) fn rebase(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let mut command = self.command();
        if let GitAction::RebaseInteractive { plan, branches, .. } = action {
            if !plan.problems().is_empty() {
                return Err(GitProblem::InvalidPlan.into());
            }
            let todo = self.write_plan(plan, branches).map_err(|err| {
                let program = self.program.display().to_string();
                GitFailure::from(GitProblem::CannotRun(program, err.to_string()))
            })?;
            command.env("GIT_SEQUENCE_EDITOR", format!("cp {}", shell_quote(&todo)));
        }
        command.args(action.args()).args(self.hook_flag(action));
        let head = self.read(&["rev-parse", "HEAD"]);
        let branch = self.read(&["symbolic-ref", "--short", "HEAD"]);
        let result = self.launch(&mut command, None, cancelled);
        if result.is_err() {
            self.bring_autostash_back();
        }
        let running = self.rebase_running();
        if !running {
            self.tidy_rebase();
        }
        let Err(mut failure) = result else {
            return Ok(());
        };
        let stays = branch.is_some_and(|branch| self.stays(&branch, head));
        if running {
            failure.done = true;
            failure.files = self.conflicts();
        } else if stays && self.has_changes() && !self.was_refused() {
            return Err(GitProblem::LocalChanges.into());
        }
        Err(failure)
    }

    /// Refused by its first hook, a rebase that has not begun keeps the files it had put aside,
    /// and git then believes that it goes on.
    fn bring_autostash_back(&self) {
        let folder = self.read(&["rev-parse", "--git-path", "rebase-merge"]);
        let Some(folder) = folder.map(|folder| self.root.join(folder)) else {
            return;
        };
        let Ok(kept) = std::fs::read_to_string(folder.join("autostash")) else {
            return;
        };
        if folder.join("head-name").exists() {
            return;
        }
        // Git gives them to the stash.
        let quit = self.read(&["rebase", "--quit"]);
        let last = self.read(&["rev-parse", "refs/stash"]);
        if quit.is_some() && last.as_deref() == Some(kept.trim()) {
            self.read(&["stash", "pop", "--quiet"]);
        }
    }

    /// Writes the todo file and the messages; gives the path of the todo file.
    fn write_plan(
        &self,
        plan: &RebasePlan,
        branches: &[(String, CommitId)],
    ) -> std::io::Result<String> {
        let dir = self
            .rebase_files()
            .ok_or_else(|| std::io::Error::other("no git directory"))?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::create_dir_all(&dir)?;
        let file = |root: usize| dir.join(format!("message-{root}"));
        for (root, message) in plan.messages() {
            std::fs::write(file(root), message)?;
        }
        let quoted = |root: usize| shell_quote(&file(root).to_string_lossy());
        let todo = dir.join("todo");
        std::fs::write(&todo, plan.todo(&quoted, branches))?;
        Ok(todo.to_string_lossy().into_owned())
    }

    fn rebase_files(&self) -> Option<PathBuf> {
        let git_dir = self.read(&["rev-parse", "--absolute-git-dir"])?;
        Some(PathBuf::from(git_dir).join(REBASE_FILES))
    }

    fn rebase_running(&self) -> bool {
        let dir = self.read(&["rev-parse", "--git-path", "rebase-merge"]);
        dir.is_some_and(|dir| self.root.join(dir).exists())
    }

    /// Removes the plan and its messages once no rebase needs them.
    pub(super) fn tidy_rebase(&self) {
        if !self.rebase_running()
            && let Some(dir) = self.rebase_files()
        {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
