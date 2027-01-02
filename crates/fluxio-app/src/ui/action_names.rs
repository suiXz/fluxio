//! What each action is called in the journal.

use fluxio_git::actions::{GitAction, MergeMode, PullMode};
use rust_i18n::t;

use super::notifications::home_path;

/// The name of an action, with what it is about when that is short.
pub(super) fn action_name(action: &GitAction) -> String {
    match action {
        GitAction::Switch { branch }
        | GitAction::Track { branch, .. }
        | GitAction::Detach { tag: branch, .. } => t!("journal.name.checkout", name = branch),
        GitAction::Create { branch, .. } => t!("journal.name.create", name = branch),
        GitAction::Rename { from, .. } => t!("journal.name.rename", name = from),
        GitAction::Delete { branch, .. } => t!("journal.name.delete", name = branch),
        GitAction::DeleteBranches { .. } => t!("journal.name.delete_branches"),
        GitAction::DeleteRemoteBranch { name, remote, .. }
        | GitAction::DeleteRemoteTag { name, remote } => {
            t!("journal.name.delete", name = format!("{remote}/{name}"))
        }
        GitAction::SetUpstream { branch, .. } => t!("journal.name.upstream", name = branch),
        GitAction::RestoreBranch { branch: name, .. }
        | GitAction::RestoreRemoteBranch { name, .. }
        | GitAction::RestoreTag { name, .. } => t!("journal.name.restore", name = name),
        GitAction::RestoreBranches { .. }
        | GitAction::MoveBranch { .. }
        | GitAction::UndoTo { .. }
        | GitAction::MoveHead { .. }
        | GitAction::UndoReset { .. }
        | GitAction::UndoFlow(_)
        | GitAction::BringBack { .. }
        | GitAction::TakePatchBack { .. }
        | GitAction::RestoreStash { .. } => t!("journal.name.undo"),
        GitAction::ResetBranch { branch, .. } => t!("journal.name.reset", name = branch),
        GitAction::AddRemote { name, .. } => t!("journal.name.add_remote", name = name),
        GitAction::RenameRemote { from: name, .. } | GitAction::SetRemoteAddress { name, .. } => {
            t!("journal.name.edit_remote", name = name)
        }
        GitAction::RemoveRemote { name } => t!("journal.name.remove_remote", name = name),
        GitAction::Fetch { .. } | GitAction::Deepen { .. } => t!("fetch.button"),
        GitAction::ChooseFolders { .. } => t!("journal.name.folders"),
        GitAction::Pull { mode, .. } => match mode {
            PullMode::Rebase => t!("pull.mode.rebase"),
            PullMode::RebaseMerges => t!("pull.mode.rebase_merges"),
            PullMode::Merge | PullMode::FastForward => t!("pull.button"),
        },
        GitAction::Push { .. } => t!("push.button"),
        GitAction::PushTag { name, .. } => t!("journal.name.push", name = name),
        GitAction::PushTags { .. } => t!("journal.name.push_tags"),
        GitAction::ForcePush { .. } => t!("push.force.button"),
        GitAction::PrepareFlow { .. } => t!("journal.name.prepare_flow"),
        GitAction::FinishFlow(_) => t!("journal.name.finish_flow"),
        GitAction::Stage { .. } | GitAction::Patch { reverse: false, .. } => t!("stage.file"),
        GitAction::Unstage { .. } | GitAction::Patch { .. } => t!("unstage.file"),
        GitAction::Discard { .. } | GitAction::DiscardLines { .. } => t!("journal.name.discard"),
        GitAction::RevertLines { .. } => t!("lines.revert"),
        GitAction::TakeVersion { .. } => t!("journal.name.take_version"),
        GitAction::SaveCopy { .. } => t!("journal.name.save_copy"),
        GitAction::Commit { .. } => t!("commit.button"),
        GitAction::Amend { .. } => t!("commit.amend.button"),
        GitAction::StashPush { .. } => t!("journal.name.stash"),
        GitAction::StashApply { .. } => t!("journal.name.stash_apply"),
        GitAction::StashPop { .. } => t!("journal.name.stash_pop"),
        GitAction::StashDrop { .. } => t!("journal.name.stash_drop"),
        GitAction::TakeFromStash { .. } => t!("journal.name.stash_take"),
        GitAction::RenameStash { .. } => t!("journal.name.stash_rename"),
        GitAction::ApplyPatch { .. } => t!("journal.name.apply_patch"),
        GitAction::ExportPatch { .. } => t!("journal.name.export_patch"),
        GitAction::CherryPick { .. } => t!("journal.name.cherry_pick"),
        GitAction::Revert { .. } => t!("journal.name.revert"),
        GitAction::Merge { mode, .. } => match mode {
            MergeMode::Squash => t!("journal.name.squash"),
            _ => t!("pull.merge_now"),
        },
        GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. } => t!("pull.rebase_now"),
        GitAction::ResolveWhole { .. } => t!("journal.name.resolve"),
        GitAction::Unresolve { .. } => t!("journal.name.unresolve"),
        GitAction::Continue(_) | GitAction::KeepEmpty => t!("journal.name.continue"),
        GitAction::SkipCommit(_) => t!("journal.name.skip"),
        GitAction::Abort(_) => t!("journal.name.abort"),
        GitAction::CreateTag { name, .. } => t!("journal.name.tag", name = name),
        GitAction::DeleteTag { name, .. } => t!("journal.name.delete", name = name),
        GitAction::AddWorktree { path, .. } => {
            t!("journal.name.add_worktree", name = home_path(path))
        }
        GitAction::RemoveWorktree { path, .. } => {
            t!("journal.name.remove_worktree", name = home_path(path))
        }
        GitAction::LockWorktree { .. } => t!("journal.name.lock_worktree"),
        GitAction::UnlockWorktree { .. } => t!("journal.name.unlock_worktree"),
        GitAction::PruneWorktrees => t!("journal.name.prune_worktrees"),
        GitAction::PullLargeFiles | GitAction::DownloadLargeFile { .. } => {
            t!("journal.name.large_files")
        }
        GitAction::SendLargeFiles { .. } => t!("journal.name.send_large_files"),
        GitAction::AddSubmodule { path, .. } => t!("journal.name.add_submodule", name = path),
        GitAction::UpdateSubmodules { .. } => t!("journal.name.update_submodules"),
        GitAction::SyncSubmodules => t!("journal.name.sync_submodules"),
        GitAction::RemoveSubmodule { path, .. } => t!("journal.name.remove_submodule", name = path),
        GitAction::RestoreSubmodule { path } => t!("journal.name.restore", name = path),
        GitAction::ResolveSubmodule { .. } => t!("journal.name.resolve"),
    }
    .into_owned()
}
