//! The git command of each action.

use fluxio_core::{CommitId, OperationKind, PushTarget};

use super::{DEEPER, GitAction, GitStage, MergeMode, WorktreeTarget};
use crate::sparse;

impl GitAction {
    pub(crate) fn args(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch } => vec!["switch", "--no-guess", branch],
            GitAction::Track { branch, remote_ref } => {
                vec!["switch", "--create", branch, "--track", remote_ref]
            }
            GitAction::Create {
                branch,
                at,
                switch: true,
            } => vec!["switch", "--no-track", "--create", branch, at.as_str()],
            GitAction::Create { branch, at, .. } => {
                vec!["branch", "--no-track", branch, at.as_str()]
            }
            GitAction::Rename { from, to } => vec!["branch", "--move", from, to],
            // What it loses was shown: git only knows about HEAD and the followed branch.
            GitAction::Delete { branch, .. } => vec!["branch", "--delete", "--force", branch],
            // Followed by the branch it followed.
            GitAction::RestoreBranch { branch, at, .. } => {
                vec!["branch", "--no-track", branch, at.as_str()]
            }
            GitAction::SetUpstream {
                branch,
                upstream: Some(upstream),
            } => vec!["branch", "--set-upstream-to", upstream, branch],
            GitAction::SetUpstream { branch, .. } => vec!["branch", "--unset-upstream", branch],
            GitAction::AddRemote { name, address } => vec!["remote", "add", "--", name, address],
            GitAction::RenameRemote { from, to } => vec!["remote", "rename", "--", from, to],
            GitAction::SetRemoteAddress {
                name,
                address,
                push,
            } => {
                let mut args = vec!["remote", "set-url"];
                args.extend(push.then_some("--push"));
                args.extend(["--", name, address]);
                args
            }
            GitAction::RemoveRemote { name } => vec!["remote", "remove", "--", name],
            GitAction::Fetch { remote: None } => vec!["fetch", "--all"],
            GitAction::Fetch {
                remote: Some(remote),
            } => vec!["fetch", "--", remote],
            GitAction::Deepen {
                remote,
                whole: true,
            } => vec!["fetch", "--unshallow", "--", remote],
            GitAction::Deepen { remote, .. } => vec!["fetch", "--deepen", DEEPER, "--", remote],
            GitAction::ChooseFolders { folders: Some(_) } => {
                vec!["sparse-checkout", "set", "--cone", "--stdin"]
            }
            GitAction::ChooseFolders { folders: None } => vec!["sparse-checkout", "disable"],
            // Followed by the merge.
            GitAction::Pull { remote, .. } => vec!["fetch", remote],
            // Git has no `merge --abort` for it.
            GitAction::Abort(OperationKind::Squash) => vec!["reset", "--merge"],
            GitAction::Abort(kind) => vec![command_of(*kind), "--abort"],
            GitAction::Continue(OperationKind::Squash) => vec!["commit"],
            GitAction::Continue(kind) => vec![command_of(*kind), "--continue"],
            GitAction::SkipCommit(kind) => vec![command_of(*kind), "--skip"],
            GitAction::KeepEmpty => vec!["commit", "--allow-empty", "--no-edit"],
            // Never --hard: a file changed since is kept, or the reset is refused.
            GitAction::UndoTo { to, .. } => vec!["reset", "--keep", to.as_str()],
            // Whatever the settings: work inside a submodule is never erased.
            GitAction::ResetBranch { to, mode, .. } => {
                vec!["reset", "--no-recurse-submodules", mode.flag(), to.as_str()]
            }
            // Done step by step.
            GitAction::UndoReset { .. } => Vec::new(),
            GitAction::MoveHead {
                from: Some(_),
                to: Some(to),
                ..
            } => vec!["reset", "--soft", to.as_str()],
            // The empty value refuses a branch that has a commit.
            GitAction::MoveHead { to: Some(to), .. } => vec!["update-ref", "HEAD", to.as_str(), ""],
            GitAction::MoveHead { from, to: None, .. } => {
                let mut args = vec!["update-ref", "-d", "HEAD"];
                args.extend(from.as_ref().map(CommitId::as_str));
                args
            }
            GitAction::MoveBranch { branch, to, .. } => {
                vec!["branch", "--force", branch, to.as_str()]
            }
            // The message is the value of -m, whatever it starts with.
            // `--ff` for the settings that ask for a merge commit: git refuses both together.
            GitAction::Merge {
                commit,
                mode: MergeMode::Squash,
                message: _,
            } => vec!["merge", "--ff", "--squash", commit.as_str()],
            // No commit is made: with an empty message, git would leave HEAD where it is.
            GitAction::Merge {
                commit,
                mode: MergeMode::FastForwardOnly,
                message: _,
            } => vec!["merge", "--ff-only", commit.as_str()],
            GitAction::Merge {
                commit,
                mode,
                message,
            } => vec![
                "merge",
                mode.flag(),
                "--no-edit",
                "-m",
                message,
                commit.as_str(),
            ],
            GitAction::Revert { commits, mainline } => {
                let mut args = vec!["revert", "--no-edit"];
                args.extend(
                    parent_number(*mainline)
                        .map(|n| ["-m", n])
                        .into_iter()
                        .flatten(),
                );
                args.extend(commits.iter().map(CommitId::as_str));
                args
            }
            GitAction::CherryPick { commits, mainline } => {
                let mut args = vec!["cherry-pick"];
                args.extend(
                    parent_number(*mainline)
                        .map(|n| ["-m", n])
                        .into_iter()
                        .flatten(),
                );
                args.extend(commits.iter().map(CommitId::as_str));
                args
            }
            // Whatever the user's settings: the plan says it all.
            GitAction::Rebase { onto, autostash }
            | GitAction::RebaseInteractive {
                onto, autostash, ..
            } => {
                let mut args = vec![
                    "-c",
                    "rebase.updateRefs=false",
                    "-c",
                    "rebase.autoSquash=false",
                ];
                args.extend(["-c", "rebase.missingCommitsCheck=ignore", "rebase"]);
                if matches!(self, GitAction::RebaseInteractive { .. }) {
                    args.extend(["--interactive", "--no-rebase-merges"]);
                }
                args.push(if *autostash {
                    "--autostash"
                } else {
                    "--no-autostash"
                });
                if let GitAction::RebaseInteractive { plan, .. } = self {
                    // The commits of the plan are the ones after its base, whatever `onto` is.
                    args.extend(["--onto", onto.as_str(), plan.base.as_str()]);
                } else {
                    args.push(onto.as_str());
                }
                args
            }
            // Followed by the staging of the versions kept, and by the deletions.
            GitAction::ResolveWhole { stage, .. } => {
                let side = match stage {
                    GitStage::Ours => "--ours",
                    GitStage::Theirs => "--theirs",
                };
                vec![
                    "--literal-pathspecs",
                    "checkout",
                    side,
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ]
            }
            // Followed by the files on the disk.
            GitAction::Unresolve { .. } => vec!["update-index", "-z", "--index-info"],
            // Followed by the lease, the remote and what to send.
            GitAction::Push { target, .. } | GitAction::ForcePush { target, .. } => {
                let mut args = vec!["push", "--porcelain"];
                args.extend(target.follow.then_some("--set-upstream"));
                args
            }
            GitAction::Stage { .. } => vec![
                "--literal-pathspecs",
                "add",
                "--all",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Unstage { .. } => vec![
                "--literal-pathspecs",
                "reset",
                "--quiet",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Patch { reverse, .. } => {
                // Exactly these lines, whatever the user's settings on spaces.
                let mut args = vec!["-c", "apply.ignoreWhitespace=no", "apply", "--cached"];
                args.push("--whitespace=nowarn");
                args.extend(reverse.then_some("--reverse"));
                args
            }
            GitAction::Commit { .. } => vec!["commit", "--file=-"],
            GitAction::Amend { .. } => vec!["commit", "--amend", "--file=-"],
            // A few files take more than one command.
            GitAction::StashPush { message, .. } if message.is_empty() => {
                vec!["stash", "push", "--include-untracked"]
            }
            GitAction::StashPush { message, .. } => {
                vec!["stash", "push", "--include-untracked", "--message", message]
            }
            // Even where a sparse checkout leaves the file out.
            GitAction::TakeVersion { commit, .. } => vec![
                "--literal-pathspecs",
                "restore",
                "--worktree",
                "--ignore-skip-worktree-bits",
                "--source",
                commit.as_str(),
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            // Followed by the current number of the stash.
            GitAction::StashApply { .. } => vec!["stash", "apply"],
            GitAction::StashPop { .. } => vec!["stash", "pop"],
            GitAction::StashDrop { .. } => vec!["stash", "drop"],
            GitAction::RestoreStash { stash, message } => {
                vec!["stash", "store", "--message", message, stash.as_str()]
            }
            // Annotated by its message: `--annotate` would leave it without its signature.
            GitAction::CreateTag {
                name,
                at,
                message: Some(_),
            } => vec!["tag", "--file=-", name, at.as_str()],
            // A light tag cannot be signed, and git would ask for a message.
            GitAction::CreateTag { name, at, .. } => vec!["tag", "--no-sign", name, at.as_str()],
            GitAction::Detach { at, .. } => vec!["switch", "--detach", at.as_str()],
            // Followed by the full name of the tag, then what it must still be.
            GitAction::DeleteTag { .. } => vec!["update-ref", "-d"],
            // Followed by the full name of the tag; the empty value refuses an existing one.
            GitAction::RestoreTag { .. } => vec!["update-ref"],
            // Followed by the remote and the full name of the tag.
            GitAction::PushTag { .. } => vec!["push", "--porcelain"],
            GitAction::PushTags { remote } => vec!["push", "--porcelain", "--tags", remote],
            GitAction::DeleteRemoteTag { .. } => vec!["push", "--porcelain", "--delete"],
            // Followed by what the branch must be there, the remote and the branch.
            GitAction::DeleteRemoteBranch { .. } | GitAction::RestoreRemoteBranch { .. } => {
                vec!["push", "--porcelain"]
            }
            // Followed by the folder, then the branch or the commit.
            GitAction::AddWorktree { target, .. } => match target {
                WorktreeTarget::Branch(_) => vec!["worktree", "add"],
                WorktreeTarget::NewBranch { name, .. } => vec!["worktree", "add", "-b", name],
                WorktreeTarget::Track { name, .. } => {
                    vec!["worktree", "add", "--track", "-b", name]
                }
                WorktreeTarget::Detached(_) => vec!["worktree", "add", "--detach"],
            },
            // Followed by the folder; a second --force lifts a lock.
            GitAction::RemoveWorktree { force, locked, .. } => {
                let mut args = vec!["worktree", "remove"];
                args.extend((*force || *locked).then_some("--force"));
                args.extend(locked.then_some("--force"));
                args
            }
            GitAction::LockWorktree { reason, .. } if reason.is_empty() => vec!["worktree", "lock"],
            GitAction::LockWorktree { reason, .. } => vec!["worktree", "lock", "--reason", reason],
            GitAction::UnlockWorktree { .. } => vec!["worktree", "unlock"],
            GitAction::PruneWorktrees => vec!["worktree", "prune"],
            GitAction::UpdateSubmodules { paths } => {
                let mut args = vec!["submodule", "update", "--init", "--recursive", "--"];
                args.extend(paths.iter().map(String::as_str));
                args
            }
            // Followed by the remote and the ids, a part at a time.
            GitAction::SendLargeFiles { .. } => vec!["lfs", "push", "--object-id"],
            // Several commands: see `discard.rs`, `rename_stash.rs`, `take_from_stash.rs`,
            // `save_copy.rs`, `patch.rs`, `patch_apply.rs`, `gitflow.rs`, `finish_flow.rs`.
            GitAction::Discard { .. }
            | GitAction::DiscardLines { .. }
            | GitAction::RevertLines { .. }
            | GitAction::RenameStash { .. }
            | GitAction::TakeFromStash { .. }
            | GitAction::SaveCopy { .. }
            | GitAction::DeleteBranches { .. }
            | GitAction::RestoreBranches { .. }
            | GitAction::ExportPatch { .. }
            | GitAction::ApplyPatch { .. }
            | GitAction::TakePatchBack { .. }
            | GitAction::BringBack { .. }
            | GitAction::PrepareFlow { .. }
            | GitAction::FinishFlow(_)
            | GitAction::UndoFlow(_) => Vec::new(),
            GitAction::PullLargeFiles => vec!["lfs", "pull"],
            GitAction::DownloadLargeFile { .. } => vec!["lfs", "smudge", "--"],
            GitAction::SyncSubmodules => vec!["submodule", "sync", "--recursive"],
            GitAction::AddSubmodule { url, path, branch } => {
                let mut args = vec!["submodule", "add"];
                if let Some(branch) = branch {
                    args.extend(["-b", branch]);
                }
                args.extend(["--", url, path]);
                args
            }
            // Followed by the removal from the index and the disk.
            GitAction::RemoveSubmodule { path, .. } => {
                vec!["submodule", "deinit", "--force", "--", path]
            }
            // Followed by the line for the index.
            GitAction::ResolveSubmodule { .. } => vec!["update-index", "--cacheinfo"],
            // Followed by the checkout of `.gitmodules` and of the submodule.
            GitAction::RestoreSubmodule { path } => vec!["reset", "-q", "--", ".gitmodules", path],
        }
    }

    /// What git reads on its input: names and messages of any length, never read as options.
    pub(super) fn input(&self) -> Option<Vec<u8>> {
        match self {
            GitAction::Stage { paths }
            | GitAction::Unstage { paths }
            | GitAction::TakeVersion { paths, .. } => Some(paths.join("\0").into_bytes()),
            GitAction::Commit { message } | GitAction::Amend { message, .. } => {
                Some(message.clone().into_bytes())
            }
            GitAction::ChooseFolders { folders } => folders.as_deref().map(sparse::written),
            GitAction::Patch { patch, .. } => Some(patch.clone()),
            GitAction::CreateTag {
                message: Some(message),
                ..
            } => Some(message.clone().into_bytes()),
            _ => None,
        }
    }

    /// What comes after `args`, written in full: where a push goes and what it sends, the name of
    /// a tag.
    pub(super) fn last_args(&self) -> Vec<String> {
        let tag = |name: &str| format!("refs/tags/{name}");
        let refspec = |branch: &str, target: &PushTarget| {
            format!("refs/heads/{branch}:refs/heads/{}", target.branch)
        };
        match self {
            GitAction::Push { branch, target } => {
                vec![target.remote.clone(), refspec(branch, target)]
            }
            GitAction::ForcePush {
                branch,
                target,
                expected,
            } => {
                // Never plain --force: what the user was shown is what may be replaced.
                let expected = expected.as_ref().map_or("", CommitId::as_str);
                let lease = format!("--force-with-lease=refs/heads/{}:{expected}", target.branch);
                vec![lease, target.remote.clone(), refspec(branch, target)]
            }
            GitAction::DeleteTag { name, object } => vec![tag(name), object.to_string()],
            GitAction::RestoreTag { name, object } => {
                vec![tag(name), object.to_string(), String::new()]
            }
            GitAction::PushTag { name, remote } => {
                vec![remote.clone(), format!("{}:{}", tag(name), tag(name))]
            }
            GitAction::DeleteRemoteTag { name, remote } => vec![remote.clone(), tag(name)],
            GitAction::DeleteRemoteBranch {
                name,
                remote,
                expected,
            } => vec![
                format!("--force-with-lease=refs/heads/{name}:{expected}"),
                remote.clone(),
                format!(":refs/heads/{name}"),
            ],
            // The empty value refuses a branch that exists.
            GitAction::RestoreRemoteBranch { name, remote, at } => vec![
                format!("--force-with-lease=refs/heads/{name}:"),
                remote.clone(),
                format!("{at}:refs/heads/{name}"),
            ],
            _ => Vec::new(),
        }
    }

    /// Stash the action is about: git renumbers them, only their commit tells them apart.
    pub(super) fn stash(&self) -> Option<&CommitId> {
        match self {
            GitAction::StashApply { stash }
            | GitAction::StashPop { stash }
            | GitAction::StashDrop { stash } => Some(stash),
            _ => None,
        }
    }
}

/// `-m` takes the parent as a number from 1.
fn parent_number(mainline: Option<u8>) -> Option<&'static str> {
    const NUMBERS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    NUMBERS.get(usize::from(mainline?).checked_sub(1)?).copied()
}

/// The git command that runs an operation.
fn command_of(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Merge | OperationKind::Squash | OperationKind::Flow => "merge",
        OperationKind::Rebase => "rebase",
        OperationKind::CherryPick => "cherry-pick",
        OperationKind::Revert => "revert",
        OperationKind::Patch => "am",
    }
}
