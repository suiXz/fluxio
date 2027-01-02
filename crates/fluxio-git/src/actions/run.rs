//! Runs the actions: the way each one goes, and how its failure is told.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, OperationKind, safe_to_copy, without_secrets};

use super::push::is_rejected;
use super::{GitAction, GitFailure, GitProblem, MergeMode, check_names};
use crate::ask;
use crate::hook_run::{HookTrouble, HookWatch};
use crate::on_demand;
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;
use crate::server;
use crate::signing;

/// The user's git, in one repository.
#[derive(Clone, Debug)]
pub struct Git {
    pub program: PathBuf,
    pub env: TerminalEnv,
    pub root: PathBuf,
}

impl Git {
    pub fn run(&self, action: &GitAction) -> Result<(), GitFailure> {
        self.run_until(action, &AtomicBool::new(false))
    }

    /// Stops git as soon as `cancelled` is set; the failure is then empty.
    pub fn run_until(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        self.told(action, |git| git.perform(action, cancelled))
    }

    /// Runs an action, and says better what git says of a server it could not use.
    pub(crate) fn told<T>(
        &self,
        action: &GitAction,
        run: impl FnOnce(&Git) -> Result<T, GitFailure>,
    ) -> Result<T, GitFailure> {
        let mut git = self.clone();
        // Any action may need files that the clone left on the server.
        let on_demand = on_demand::is_partial_clone(&self.root);
        git.env.english = action.uses_network() || on_demand;
        let hooks = self.env.hooks.as_ref();
        let may_begin = hooks.is_some() && action.leaves_operation() && self.under_way().is_none();
        run(&git).map_err(|mut failure| {
            if let Some(hook) = hooks.and_then(HookWatch::refusal)
                && failure.problem.is_none()
                && failure.files.is_empty()
                // A checkout is told as failed when only its last hook has.
                && (!hook.is_after() || failure.done && action.checks_out().is_some())
            {
                if hook.why == HookTrouble::Stopped && may_begin {
                    self.abort_what_began(&mut failure);
                }
                failure.problem = Some(GitProblem::Hook(Box::new(hook)));
            }
            // Git names the address it could not reach, its password included.
            failure.message = without_secrets(&failure.message).into_owned();
            if action.uses_network() && failure.problem.is_none() {
                failure.problem = server::explain(&failure.message, action.sends());
            }
            if on_demand
                && matches!(failure.problem, None | Some(GitProblem::Unreachable(_)))
                && on_demand::lacked_files(&failure.message)
            {
                let server = server::explain(&failure.message, false);
                let unreachable = matches!(server, None | Some(GitProblem::Unreachable(_)));
                failure.problem = match unreachable {
                    true => Some(GitProblem::FilesNotReceived),
                    false => server,
                };
            }
            if failure.problem.is_none() && ask::is_wrong_passphrase(&failure.message) {
                failure.problem = Some(GitProblem::WrongPassphrase);
            }
            if failure.problem.is_none() && action.signs() {
                failure.problem = signing::explain(&failure.message).map(GitProblem::CannotSign);
            }
            failure
        })
    }

    /// Whether a hook made git give up.
    pub(crate) fn was_refused(&self) -> bool {
        let refusal = self.env.hooks.as_ref().and_then(HookWatch::refusal);
        refusal.is_some_and(|hook| !hook.is_after())
    }

    /// Set when the user wants the action without its hooks.
    pub(super) fn hook_flag(&self, action: &GitAction) -> Option<&'static str> {
        action.hook_flag().filter(|_| self.env.without_hooks)
    }

    /// Everything is as before an action whose hook was stopped.
    fn abort_what_began(&self, failure: &mut GitFailure) {
        let Some(kind) = self.under_way() else {
            return;
        };
        let abort = GitAction::Abort(kind);
        let never = AtomicBool::new(false);
        if kind == OperationKind::Squash {
            failure.done &= self.abort_squash(&never).is_err();
            return;
        }
        if kind == OperationKind::Flow {
            failure.done &= self.finish_flow(&abort, &never).is_err();
            return;
        }
        let aborted = self.launch(self.command().args(abort.args()), None, &never);
        failure.done &= aborted.is_err();
    }

    /// The same git, which has forgotten its login for `address` and asks for another one.
    pub fn forget_login(self, address: &str) -> Self {
        // Git never says which account the address of a remote names.
        let remotes = self.read(&["remote", "--verbose"]).unwrap_or_default();
        let written = remotes
            .lines()
            .filter_map(|line| line.split_once('\t')?.1.rsplit_once(" ("))
            .map(|(written, _)| written)
            .find(|written| server::is_same(&safe_to_copy(written), address))
            .unwrap_or(address);
        let env = server::forget_login(&self.program, &self.env, &self.root, written);
        Self { env, ..self }
    }

    /// Checks an action, then takes its way. Every action is named here, without `_`: a new one
    /// does not compile until it has a way.
    fn perform(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        check_names(action)?;
        self.check_series(action)?;
        self.check_seen(action)?;
        let first = || self.launch(self.command().args(action.args()), None, cancelled);
        match action {
            GitAction::Stage { paths }
            | GitAction::Unstage { paths }
            | GitAction::TakeVersion { paths, .. }
                if paths.is_empty() =>
            {
                Ok(())
            }
            GitAction::TakeVersion {
                commit,
                paths,
                replace,
            } => {
                self.check_taken(commit, paths, *replace, cancelled)?;
                self.one_command(action, cancelled)
            }
            GitAction::Discard { changed, new, .. } => self.discard(changed, new, cancelled),
            GitAction::DiscardLines { path, content, .. }
            | GitAction::RevertLines { path, content, .. } => self.discard_lines(path, content),
            GitAction::RenameStash { stash, name } => self.rename_stash(stash, name),
            GitAction::ExportPatch { what, to } => self.export_patch(what, to, cancelled).map(drop),
            GitAction::ApplyPatch { patch, commits } => {
                self.apply_patch(action, patch, *commits > 0, cancelled)
            }
            GitAction::TakePatchBack { patch } => self.take_patch_back(patch, cancelled),
            GitAction::SaveCopy { commit, path, to } => self.save_copy(commit, path, to),
            GitAction::TakeFromStash { stash, paths } => {
                self.take_from_stash(action, stash, paths, cancelled)
            }
            GitAction::PrepareFlow { flow } => self.prepare_flow(flow, cancelled),
            GitAction::FinishFlow(_)
            | GitAction::UndoFlow(_)
            | GitAction::Continue(OperationKind::Flow)
            | GitAction::SkipCommit(OperationKind::Flow)
            | GitAction::Abort(OperationKind::Flow) => {
                self.finish_flow(action, cancelled).map(drop)
            }
            GitAction::BringBack { files } => self.bring_back(files, cancelled),
            GitAction::StashPush { message, paths } if !paths.is_empty() => {
                self.stash_files(message, paths, cancelled)
            }
            GitAction::Pull {
                branch,
                upstream,
                mode,
                stash,
                accepted,
                ..
            } => {
                let mut fetch = self.pruning_command();
                fetch.args(action.args());
                self.noting_gone(|| self.launch(&mut fetch, None, cancelled))?;
                self.bring(branch, upstream, *mode, *stash, *accepted)
            }
            GitAction::Fetch { .. } => {
                let mut fetch = self.pruning_command();
                fetch.args(action.args());
                self.noting_gone(|| self.launch(&mut fetch, None, cancelled))
            }
            GitAction::Merge {
                commit,
                mode: MergeMode::FastForwardOnly,
                ..
            } if !self.is_in_line(commit) => Err(GitProblem::CannotFastForward.into()),
            GitAction::Merge {
                commit,
                mode: MergeMode::Squash,
                message,
            } => self.squash(action, commit, message, cancelled),
            GitAction::Continue(OperationKind::Squash) => self.end_squash(cancelled),
            GitAction::Abort(OperationKind::Squash) => self.abort_squash(cancelled),
            GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => {
                self.rebase(action, cancelled)
            }
            GitAction::ResolveWhole { keep, delete, .. } => {
                self.resolve_whole(action, keep, delete, cancelled)
            }
            GitAction::Unresolve { paths } => self.unresolve(action, paths, cancelled),
            GitAction::RestoreBranch {
                branch, upstream, ..
            } => {
                first()?;
                self.follow_again(branch, upstream.as_ref(), cancelled)
            }
            GitAction::UndoReset {
                from,
                to,
                mode,
                kept,
                ..
            } => self.undo_reset([from, to], *mode, kept, cancelled),
            GitAction::Push { branch, target } | GitAction::ForcePush { branch, target, .. } => {
                if self.env.without_hooks {
                    self.send_like_hook(branch, &target.remote, cancelled)?;
                }
                let forgotten = self.large_files_forgotten(branch, &target.remote);
                self.one_command(action, cancelled)?;
                self.tell_not_sent(forgotten);
                Ok(())
            }
            GitAction::PushTag { .. }
            | GitAction::PushTags { .. }
            | GitAction::DeleteRemoteTag { .. } => self.push_tags(action, cancelled).map(drop),
            GitAction::DeleteRemoteBranch { .. } => {
                self.delete_on_remote(action, cancelled).map(drop)
            }
            GitAction::DeleteBranches { branches } => {
                self.delete_branches(branches, cancelled).map(drop)
            }
            GitAction::RestoreBranches { branches } => self.restore_branches(branches, cancelled),
            GitAction::AddWorktree { path, .. }
            | GitAction::RemoveWorktree { path, .. }
            | GitAction::LockWorktree { path, .. }
            | GitAction::UnlockWorktree { path } => self.worktree(action, path, cancelled),
            GitAction::AddSubmodule { .. }
            | GitAction::UpdateSubmodules { .. }
            | GitAction::RemoveSubmodule { .. }
            | GitAction::RestoreSubmodule { .. }
            | GitAction::ResolveSubmodule { .. } => self.submodule(action, cancelled),
            GitAction::SendLargeFiles {
                remote,
                ids,
                in_hook,
            } => self.send_large_files(remote, ids, *in_hook, cancelled),
            GitAction::PullLargeFiles => self.pull_large_files(cancelled),
            GitAction::DownloadLargeFile { path, pointers } => {
                self.download_large_file(path, pointers, cancelled)
            }
            GitAction::Switch { .. }
            | GitAction::Track { .. }
            | GitAction::Create { .. }
            | GitAction::Rename { .. }
            | GitAction::Delete { .. }
            | GitAction::SetUpstream { .. }
            | GitAction::RestoreRemoteBranch { .. }
            | GitAction::MoveBranch { .. }
            | GitAction::UndoTo { .. }
            | GitAction::MoveHead { .. }
            | GitAction::ResetBranch { .. }
            | GitAction::AddRemote { .. }
            | GitAction::RenameRemote { .. }
            | GitAction::SetRemoteAddress { .. }
            | GitAction::RemoveRemote { .. }
            | GitAction::Deepen { .. }
            | GitAction::ChooseFolders { .. }
            | GitAction::Stage { .. }
            | GitAction::Unstage { .. }
            | GitAction::Patch { .. }
            | GitAction::Commit { .. }
            | GitAction::Amend { .. }
            | GitAction::StashPush { .. }
            | GitAction::StashApply { .. }
            | GitAction::StashPop { .. }
            | GitAction::StashDrop { .. }
            | GitAction::RestoreStash { .. }
            | GitAction::CherryPick { .. }
            | GitAction::Revert { .. }
            | GitAction::Merge { .. }
            | GitAction::Continue(_)
            | GitAction::SkipCommit(_)
            | GitAction::KeepEmpty
            | GitAction::Abort(_)
            | GitAction::CreateTag { .. }
            | GitAction::DeleteTag { .. }
            | GitAction::RestoreTag { .. }
            | GitAction::Detach { .. }
            | GitAction::PruneWorktrees
            | GitAction::SyncSubmodules => self.one_command(action, cancelled),
        }
    }

    /// Runs an action that is one command, and what some leave to do after it.
    pub(crate) fn one_command(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let mut command = self.command();
        match action {
            // `merge --continue` takes no option; it is this command.
            GitAction::Continue(OperationKind::Merge) if self.env.without_hooks => {
                command.args(["commit", "--no-verify"])
            }
            _ => command.args(action.args()).args(self.hook_flag(action)),
        };
        if let Some(stash) = action.stash() {
            let number = self.stash_number(stash).ok_or(GitProblem::StashGone)?;
            command.arg(format!("stash@{{{number}}}"));
        }
        command.args(action.last_args());
        let conflicts_before = action.may_conflict() && !self.conflicts().is_empty();
        let starts_series = action.is_series() && !self.in_series();
        let mut result = self.launch(&mut command, action.input(), cancelled);
        if result.is_ok() && *action == GitAction::KeepEmpty && self.in_series() {
            let rest = GitAction::Continue(OperationKind::CherryPick);
            result = self.launch(self.command().args(rest.args()), None, cancelled);
        }
        if let GitAction::Abort(OperationKind::Rebase)
        | GitAction::Continue(OperationKind::Rebase)
        | GitAction::SkipCommit(OperationKind::Rebase) = action
        {
            self.tidy_rebase();
        }
        let Err(failure) = result else {
            return Ok(());
        };
        if starts_series && self.is_blocked() {
            // All of it or nothing: git would pass over the commit if it went on.
            let kind = match action {
                GitAction::Revert { .. } => OperationKind::Revert,
                _ => OperationKind::CherryPick,
            };
            let abort = GitAction::Abort(kind);
            self.launch(self.command().args(abort.args()), None, cancelled)?;
        }
        Err(self.with_what_is_left(action, failure, conflicts_before))
    }

    /// A failure with what the action left all the same: a branch checked out, files in conflict.
    pub(crate) fn with_what_is_left(
        &self,
        action: &GitAction,
        mut failure: GitFailure,
        conflicts_before: bool,
    ) -> GitFailure {
        if is_rejected(&failure.message) {
            match action {
                GitAction::Push { .. } => return GitProblem::PushRejected.into(),
                GitAction::ForcePush { .. } => return GitProblem::RemoteMoved.into(),
                GitAction::RestoreRemoteBranch { .. } => {
                    return GitProblem::BranchOnRemote.into();
                }
                _ => {}
            }
        }
        if let Some(branch) = action.checks_out() {
            failure.done = match action {
                GitAction::Detach { at, .. } => self.is_at(at),
                _ => self.is_on(branch),
            };
            if failure.done {
                failure.files.clear();
            }
        } else if action.may_conflict() {
            let conflicts = self.conflicts();
            if !conflicts_before && !conflicts.is_empty() {
                failure.done = true;
                failure.files = conflicts;
            }
        } else {
            failure.files.clear();
        }
        failure
    }

    /// Runs a command until its end, or until `cancelled` is set.
    pub(crate) fn launch(
        &self,
        command: &mut Command,
        input: Option<Vec<u8>>,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        self.launch_output(command, input, cancelled, false)
            .map(drop)
    }

    /// Runs a command; gives what it wrote when `keep` is set: its errors, then its normal output.
    pub(crate) fn launch_output(
        &self,
        command: &mut Command,
        input: Option<Vec<u8>>,
        cancelled: &AtomicBool,
        keep: bool,
    ) -> Result<[String; 2], GitFailure> {
        process::run_whole(
            command,
            &self.env,
            input,
            cancelled,
            keep,
            Stop::Kill,
            |_| {},
        )
    }

    /// Whether `branch` is still checked out, on `head`: nothing was started.
    pub(super) fn stays(&self, branch: &str, head: Option<String>) -> bool {
        self.is_on(branch) && self.read(&["rev-parse", "HEAD"]) == head
    }

    /// Whether files git follows are changed, staged or not.
    pub(crate) fn has_changes(&self) -> bool {
        let args = [
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--ignore-submodules",
        ];
        self.read(&args).is_some_and(|said| !said.is_empty())
    }

    pub(crate) fn is_on(&self, branch: &str) -> bool {
        self.read(&["symbolic-ref", "HEAD"]) == Some(format!("refs/heads/{branch}"))
    }

    /// Whether HEAD is on this commit and on no branch.
    fn is_at(&self, commit: &CommitId) -> bool {
        self.read(&["symbolic-ref", "--quiet", "HEAD"]).is_none()
            && self.read(&["rev-parse", "HEAD"]).as_deref() == Some(commit.as_str())
    }

    fn stash_number(&self, stash: &CommitId) -> Option<usize> {
        let list = self.read(&["stash", "list", "--format=%H"])?;
        list.lines().position(|id| id == stash.as_str())
    }

    /// Files a merge left for the user to resolve.
    pub(crate) fn conflicts(&self) -> Vec<String> {
        let args = ["diff", "--name-only", "--diff-filter=U", "-z"];
        let files = self.read(&args).unwrap_or_default();
        let files = files.split('\0').filter(|file| !file.is_empty());
        files.map(str::to_owned).collect()
    }

    /// What a command that changes nothing prints.
    pub(crate) fn read(&self, args: &[&str]) -> Option<String> {
        let output = self.command().args(args).output().ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        output.status.success().then_some(text)
    }

    /// A command that is to fetch.
    pub(crate) fn pruning_command(&self) -> Command {
        let mut command = self.command();
        for setting in self.prune_settings() {
            command.args(["-c", &setting]);
        }
        command
    }

    pub(crate) fn command(&self) -> Command {
        process::git(&self.program, &self.env, &self.root)
    }
}
