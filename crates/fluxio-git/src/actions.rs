//! Acts on a repository with the user's own git, as a command typed in a terminal would.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use fluxio_core::{CommitId, OperationKind, PushTarget, RebasePlan, without_secrets};

use crate::process::{self, Stop};
use crate::programs::TerminalEnv;
use crate::rebase::shell_quote;
use crate::reset::{Followed, Kept, ResetMode};

/// Folder of the git directory where an interactive rebase keeps its plan and messages.
const REBASE_FILES: &str = "fluxio-rebase";

/// How a pull brings the commits of the followed branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PullMode {
    /// Moves forward when it can, merges otherwise.
    #[default]
    Merge,
    FastForward,
    Rebase,
}

impl PullMode {
    pub const ALL: [PullMode; 3] = [PullMode::Merge, PullMode::FastForward, PullMode::Rebase];

    pub fn code(self) -> &'static str {
        match self {
            PullMode::Merge => "merge",
            PullMode::FastForward => "ff",
            PullMode::Rebase => "rebase",
        }
    }

    pub fn from_code(code: &str) -> Option<PullMode> {
        PullMode::ALL.into_iter().find(|mode| mode.code() == code)
    }
}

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
}

impl MergeMode {
    pub const ALL: [MergeMode; 3] = [
        MergeMode::Auto,
        MergeMode::NoFastForward,
        MergeMode::FastForwardOnly,
    ];

    pub fn code(self) -> &'static str {
        match self {
            MergeMode::Auto => "auto",
            MergeMode::NoFastForward => "no-ff",
            MergeMode::FastForwardOnly => "ff-only",
        }
    }

    pub fn from_code(code: &str) -> Option<MergeMode> {
        MergeMode::ALL.into_iter().find(|mode| mode.code() == code)
    }

    fn flag(self) -> &'static str {
        match self {
            MergeMode::Auto => "--ff",
            MergeMode::NoFastForward => "--no-ff",
            MergeMode::FastForwardOnly => "--ff-only",
        }
    }
}

/// A version of a file in conflict, as git numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitStage {
    Ours,
    Theirs,
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAction {
    /// Checks out a local branch.
    Switch {
        branch: String,
    },
    /// Creates a local branch that follows a remote one, and checks it out.
    Track {
        branch: String,
        remote_ref: String,
    },
    /// Creates a branch on a commit, and checks it out if asked.
    Create {
        branch: String,
        at: CommitId,
        switch: bool,
    },
    Rename {
        from: String,
        to: String,
    },
    /// Deletes a branch still on `at`, merged or not.
    Delete {
        branch: String,
        at: CommitId,
    },
    /// Creates again a branch deleted on `at`, with what it followed.
    RestoreBranch {
        branch: String,
        at: CommitId,
        upstream: Option<Followed>,
    },
    /// Reads every remote again; the local branches and the files do not change.
    /// Adds a remote, without fetching from it.
    AddRemote {
        name: String,
        address: String,
    },
    /// Renames a remote, its branches here and what follows them.
    RenameRemote {
        from: String,
        to: String,
    },
    /// Changes where fetches come from, or where pushes go.
    SetRemoteAddress {
        name: String,
        address: String,
        push: bool,
    },
    /// Forgets a remote and its branches here; nothing changes on the server.
    RemoveRemote {
        name: String,
    },
    /// From one remote, or from them all.
    Fetch {
        remote: Option<String>,
    },
    /// Fetches from the remote, then brings the commits of the followed branch to the current one.
    Pull {
        branch: String,
        remote: String,
        /// Full name of the followed branch, as seen here.
        upstream: String,
        mode: PullMode,
        /// Puts the changed files aside during a rebase, then brings them back.
        stash: bool,
    },
    /// Stops an operation and puts everything back as it was before.
    Abort(OperationKind),
    /// Goes on with an operation once its conflicts are resolved and staged.
    Continue(OperationKind),
    /// Drops the commit a rebase, cherry-pick or revert stopped on, and goes on.
    SkipCommit(OperationKind),
    /// Commits a cherry-pick that has become empty, as it is.
    KeepEmpty,
    /// Applies the changes of commits on the current branch, in this order, each as a new commit.
    /// A merge commit goes alone, with the number of the parent its changes are taken against.
    CherryPick {
        commits: Vec<CommitId>,
        mainline: Option<u8>,
    },
    /// Joins a commit to the current branch; `message` is the one of the merge commit, if any.
    Merge {
        commit: CommitId,
        mode: MergeMode,
        message: String,
    },
    /// Brings `branch` back from `from` to `to`, keeping the uncommitted changes; refused when
    /// the branch is not current or has moved since, or when a change would be lost.
    UndoTo {
        branch: String,
        from: CommitId,
        to: CommitId,
    },
    /// Moves the current `branch` without touching the index or the files, to take a commit back
    /// or put it again; `None` is a branch without any commit. Refused like `UndoTo`.
    MoveHead {
        branch: String,
        from: Option<CommitId>,
        to: Option<CommitId>,
    },
    /// Moves the current `branch` from `from` to another commit; refused like `UndoTo`. A hard
    /// one must know the files it replaces for good, and goes through `run_keeping`.
    ResetBranch {
        branch: String,
        from: CommitId,
        to: CommitId,
        mode: ResetMode,
        replaced: Vec<String>,
    },
    /// Undoes a `ResetBranch` of this mode, with what was kept before it; refused like `UndoTo`.
    UndoReset {
        branch: String,
        from: CommitId,
        to: CommitId,
        mode: ResetMode,
        kept: Kept,
    },
    /// Puts back `branch`, not the current one, from `from` to `to`; refused once it has moved.
    MoveBranch {
        branch: String,
        from: CommitId,
        to: CommitId,
    },
    /// Undoes the changes of commits, in this order, each with a new commit; a merge commit goes
    /// alone, against the parent given.
    Revert {
        commits: Vec<CommitId>,
        mainline: Option<u8>,
    },
    /// Replays the current branch on `onto` as the plan says; `branches` are moved along with
    /// the commits they are on; `autostash` puts the changed files aside meanwhile.
    RebaseInteractive {
        onto: CommitId,
        plan: RebasePlan,
        branches: Vec<(String, CommitId)>,
        autostash: bool,
    },
    /// Replays the current branch on `onto`, every commit as it is.
    Rebase {
        onto: CommitId,
        autostash: bool,
    },
    /// Resolves a file in conflict with one whole version, or by deleting it.
    ResolveWhole {
        path: String,
        keep: Option<GitStage>,
    },
    /// Sends one branch; git refuses when the remote has commits the branch does not.
    Push {
        branch: String,
        target: PushTarget,
    },
    /// Sends one branch in place of the remote one, if that is still `expected`: `None` when it
    /// was never seen here, and must not exist.
    ForcePush {
        branch: String,
        target: PushTarget,
        expected: Option<CommitId>,
    },
    /// Puts files in the index as they are on disk, deleted ones included.
    Stage {
        paths: Vec<String>,
    },
    /// Puts files back in the index as they are in HEAD; the disk does not change.
    Unstage {
        paths: Vec<String>,
    },
    /// Puts files on disk back as they are in the index: their unstaged changes are lost.
    Restore {
        paths: Vec<String>,
    },
    /// Deletes new files; git leaves the ones it already follows, and the ignored ones.
    Clean {
        paths: Vec<String>,
    },
    /// Applies a patch to the index alone; git refuses one that does not match.
    Patch {
        patch: Vec<u8>,
        reverse: bool,
    },
    /// Commits the index.
    Commit {
        message: String,
    },
    /// Replaces the last commit, which must still be `head`, by one with the index and this message.
    Amend {
        message: String,
        head: CommitId,
    },
    /// Puts files aside, new ones included: these ones alone, or every one but the ignored files
    /// when `paths` is empty.
    StashPush {
        message: String,
        paths: Vec<String>,
    },
    /// Puts files on disk as they are in a commit, not staged. Refused, unless `replace`, when
    /// they have changes that no commit has.
    TakeVersion {
        commit: CommitId,
        paths: Vec<String>,
        replace: bool,
    },
    /// Brings the files of a stash back; the stash stays.
    StashApply {
        stash: CommitId,
    },
    /// Brings the files of a stash back, then drops it unless there is a conflict.
    StashPop {
        stash: CommitId,
    },
    /// Deletes a stash.
    StashDrop {
        stash: CommitId,
    },
    /// Lists a dropped stash again, first.
    RestoreStash {
        stash: CommitId,
        message: String,
    },
    /// Puts a tag on a commit: annotated with `message`, lightweight without.
    CreateTag {
        name: String,
        at: CommitId,
        message: Option<String>,
    },
    /// Deletes a tag while it is still `object`, its tag object or its commit.
    DeleteTag {
        name: String,
        object: CommitId,
    },
    /// Puts a deleted tag back on `object`; refused once a tag of that name exists again.
    RestoreTag {
        name: String,
        object: CommitId,
    },
    /// Sends one tag; git refuses when the remote has a tag of that name elsewhere.
    PushTag {
        name: String,
        remote: String,
    },
    /// Sends every tag the remote does not have.
    PushTags {
        remote: String,
    },
    /// Checks out the commit of a tag, on no branch.
    Detach {
        tag: String,
        at: CommitId,
    },
    /// Deletes a tag on the remote; one the remote does not have is no failure.
    DeleteRemoteTag {
        name: String,
        remote: String,
    },
    /// Adds a worktree in `path`, a folder that is missing or empty.
    AddWorktree {
        path: PathBuf,
        target: WorktreeTarget,
    },
    /// Deletes a worktree and its folder; `force` loses its changes, `locked` lifts its lock.
    RemoveWorktree {
        path: PathBuf,
        force: bool,
        locked: bool,
    },
    /// Forgets the worktrees whose folder does not exist any more.
    PruneWorktrees,
    /// Clones the submodules not cloned yet and checks out the commit the repository expects,
    /// nested ones included; every submodule when `paths` is empty.
    UpdateSubmodules {
        paths: Vec<String>,
    },
    /// Copies the URLs of `.gitmodules` to the settings, after one of them has changed.
    SyncSubmodules,
    /// Clones `url` in `path`, a folder of the repository that is missing or empty, and stages it.
    AddSubmodule {
        url: String,
        path: String,
        branch: Option<String>,
    },
    /// Takes a submodule out of the repository and deletes its folder; refused when work would be
    /// lost, unless `force`.
    RemoveSubmodule {
        path: String,
        force: bool,
    },
    /// Resolves a submodule in conflict with this commit.
    ResolveSubmodule {
        path: String,
        commit: CommitId,
    },
    /// Brings back a submodule removed and not committed, from the clone git keeps.
    RestoreSubmodule {
        path: String,
    },
}

impl GitAction {
    fn names(&self) -> Vec<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Create { branch, .. }
            | GitAction::Delete { branch, .. }
            | GitAction::RestoreBranch { branch, .. } => vec![branch],
            GitAction::Track { branch, remote_ref } => vec![branch, remote_ref],
            GitAction::Rename { from, to } => vec![from, to],
            GitAction::UndoTo { branch, .. }
            | GitAction::MoveHead { branch, .. }
            | GitAction::ResetBranch { branch, .. }
            | GitAction::UndoReset { branch, .. }
            | GitAction::MoveBranch { branch, .. } => {
                vec![branch]
            }
            GitAction::RebaseInteractive { branches, .. } => {
                branches.iter().map(|(branch, _)| branch.as_str()).collect()
            }
            GitAction::Pull {
                branch,
                remote,
                upstream,
                ..
            } => vec![branch, remote, upstream],
            GitAction::Push { branch, target } | GitAction::ForcePush { branch, target, .. } => {
                vec![branch, &target.remote, &target.branch]
            }
            GitAction::CreateTag { name, .. }
            | GitAction::DeleteTag { name, .. }
            | GitAction::RestoreTag { name, .. }
            | GitAction::Detach { tag: name, .. } => vec![name],
            GitAction::PushTag { name, remote } | GitAction::DeleteRemoteTag { name, remote } => {
                vec![name, remote]
            }
            GitAction::PushTags { remote }
            | GitAction::Fetch {
                remote: Some(remote),
            } => vec![remote],
            GitAction::AddRemote { name, .. }
            | GitAction::SetRemoteAddress { name, .. }
            | GitAction::RemoveRemote { name } => vec![name],
            GitAction::RenameRemote { from, to } => vec![from, to],
            GitAction::AddWorktree { target, .. } => match target {
                WorktreeTarget::Branch(name) | WorktreeTarget::NewBranch { name, .. } => {
                    vec![name]
                }
                WorktreeTarget::Track { name, remote_ref } => vec![name, remote_ref],
                WorktreeTarget::Detached(_) => Vec::new(),
            },
            GitAction::AddSubmodule {
                branch: Some(branch),
                ..
            } => vec![branch],
            _ => Vec::new(),
        }
    }

    /// Whether the action talks to a remote: it can be long, and can be stopped.
    pub fn uses_network(&self) -> bool {
        matches!(
            self,
            GitAction::Fetch { .. }
                | GitAction::Pull { .. }
                | GitAction::Push { .. }
                | GitAction::ForcePush { .. }
                | GitAction::PushTag { .. }
                | GitAction::PushTags { .. }
                | GitAction::DeleteRemoteTag { .. }
                | GitAction::UpdateSubmodules { .. }
                | GitAction::AddSubmodule { .. }
        )
    }

    /// Whether the action only changes the index.
    pub fn is_index_only(&self) -> bool {
        matches!(
            self,
            GitAction::Stage { .. } | GitAction::Unstage { .. } | GitAction::Patch { .. }
        )
    }

    /// What git reads on its input: names and messages of any length, never read as options.
    fn input(&self) -> Option<Vec<u8>> {
        match self {
            GitAction::Stage { paths }
            | GitAction::Unstage { paths }
            | GitAction::Restore { paths }
            | GitAction::TakeVersion { paths, .. } => Some(paths.join("\0").into_bytes()),
            GitAction::Commit { message } | GitAction::Amend { message, .. } => {
                Some(message.clone().into_bytes())
            }
            GitAction::Patch { patch, .. } => Some(patch.clone()),
            GitAction::CreateTag {
                message: Some(message),
                ..
            } => Some(message.clone().into_bytes()),
            _ => None,
        }
    }

    /// Branch on which the repository is after the action, when it changes it.
    pub fn checks_out(&self) -> Option<&str> {
        match self {
            GitAction::Switch { branch }
            | GitAction::Track { branch, .. }
            | GitAction::Create {
                branch,
                switch: true,
                ..
            } => Some(branch),
            _ => None,
        }
    }

    /// Commits the action applies, given by their ids.
    fn commits(&self) -> &[CommitId] {
        match self {
            GitAction::CherryPick { commits, .. } | GitAction::Revert { commits, .. } => commits,
            GitAction::MoveHead { to, .. } => to.as_slice(),
            GitAction::ForcePush { expected, .. } => expected.as_slice(),
            GitAction::Merge { commit, .. }
            | GitAction::Create { at: commit, .. }
            | GitAction::UndoTo { to: commit, .. }
            | GitAction::ResetBranch { to: commit, .. }
            | GitAction::UndoReset { to: commit, .. }
            | GitAction::MoveBranch { to: commit, .. }
            | GitAction::RestoreBranch { at: commit, .. }
            | GitAction::RestoreStash { stash: commit, .. }
            | GitAction::Rebase { onto: commit, .. }
            | GitAction::RebaseInteractive { onto: commit, .. }
            | GitAction::CreateTag { at: commit, .. }
            | GitAction::Detach { at: commit, .. }
            | GitAction::DeleteTag { object: commit, .. }
            | GitAction::RestoreTag { object: commit, .. }
            | GitAction::ResolveSubmodule { commit, .. }
            | GitAction::TakeVersion { commit, .. }
            | GitAction::AddWorktree {
                target:
                    WorktreeTarget::NewBranch { at: commit, .. } | WorktreeTarget::Detached(commit),
                ..
            } => std::slice::from_ref(commit),
            _ => &[],
        }
    }

    /// Stash the action is about: git renumbers them, only their commit tells them apart.
    fn stash(&self) -> Option<&CommitId> {
        match self {
            GitAction::StashApply { stash }
            | GitAction::StashPop { stash }
            | GitAction::StashDrop { stash } => Some(stash),
            _ => None,
        }
    }

    /// Whether the action may leave conflicts in the files.
    pub fn may_conflict(&self) -> bool {
        match self {
            GitAction::Pull { mode, .. } => *mode != PullMode::FastForward,
            GitAction::StashApply { .. }
            | GitAction::StashPop { .. }
            | GitAction::Continue(_)
            | GitAction::SkipCommit(_)
            | GitAction::KeepEmpty
            | GitAction::CherryPick { .. }
            | GitAction::Revert { .. }
            | GitAction::Merge { .. }
            | GitAction::Rebase { .. }
            | GitAction::RebaseInteractive { .. } => true,
            _ => false,
        }
    }

    fn args(&self) -> Vec<&str> {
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
            // Followed by the merge.
            GitAction::Pull { remote, .. } => vec!["fetch", remote],
            GitAction::Abort(kind) => vec![command_of(*kind), "--abort"],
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
            GitAction::ResolveWhole { path, keep: None } => {
                vec!["--literal-pathspecs", "rm", "--quiet", "--", path]
            }
            // Followed by the staging of the version kept.
            GitAction::ResolveWhole {
                path,
                keep: Some(side),
            } => {
                let side = match side {
                    GitStage::Ours => "--ours",
                    GitStage::Theirs => "--theirs",
                };
                vec!["--literal-pathspecs", "checkout", side, "--", path]
            }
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
            GitAction::Restore { .. } => vec![
                "--literal-pathspecs",
                "restore",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            GitAction::Clean { paths } => {
                let mut args = vec!["--literal-pathspecs", "clean", "--force", "--quiet", "--"];
                args.extend(paths.iter().map(String::as_str));
                args
            }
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
            GitAction::CreateTag {
                name,
                at,
                message: Some(_),
            } => vec!["tag", "--annotate", "--file=-", name, at.as_str()],
            GitAction::CreateTag { name, at, .. } => vec!["tag", name, at.as_str()],
            GitAction::Detach { at, .. } => vec!["switch", "--detach", at.as_str()],
            // Followed by the full name of the tag, then what it must still be.
            GitAction::DeleteTag { .. } => vec!["update-ref", "-d"],
            // Followed by the full name of the tag; the empty value refuses an existing one.
            GitAction::RestoreTag { .. } => vec!["update-ref"],
            // Followed by the remote and the full name of the tag.
            GitAction::PushTag { .. } => vec!["push", "--porcelain"],
            GitAction::PushTags { remote } => vec!["push", "--porcelain", "--tags", remote],
            GitAction::DeleteRemoteTag { .. } => vec!["push", "--porcelain", "--delete"],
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
            GitAction::PruneWorktrees => vec!["worktree", "prune"],
            GitAction::UpdateSubmodules { paths } => {
                let mut args = vec!["submodule", "update", "--init", "--recursive", "--"];
                args.extend(paths.iter().map(String::as_str));
                args
            }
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
}

/// `-m` takes the parent as a number from 1.
fn parent_number(mainline: Option<u8>) -> Option<&'static str> {
    const NUMBERS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    NUMBERS.get(usize::from(mainline?).checked_sub(1)?).copied()
}

/// The git command that runs an operation.
fn command_of(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Merge => "merge",
        OperationKind::Rebase => "rebase",
        OperationKind::CherryPick => "cherry-pick",
        OperationKind::Revert => "revert",
    }
}

/// A problem seen by Fluxio itself, for the interface to say in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitProblem {
    InvalidName(String),
    /// The commit to amend is not the last one any more.
    HeadMoved,
    /// Files were staged since the reset to undo: its undo would lose them.
    IndexChanged,
    /// Files changed again since they were erased: bringing them back would lose that.
    ChangedSince(Vec<String>),
    /// New files, not shown before, that a hard reset would replace for good.
    FilesInTheWay(Vec<String>),
    /// Files added without their content: git cannot put them aside.
    IntentToAdd(Vec<String>),
    StashGone,
    /// The files to put aside have no change any more.
    NothingToStash,
    /// Files to put aside whose changes a stash would lose: they are only staged, or in conflict.
    CannotStash(Vec<String>),
    /// Files to take from a commit have changes that no commit has.
    ChangedHere(Vec<String>),
    /// The commit does not have these files.
    NotInCommit(Vec<String>),
    /// A folder stands where a file has to be, or the other way round.
    NameTaken(Vec<String>),
    /// The files are in the stash, but what was staged of them still is.
    StashedButStaged,
    /// The branch to pull is not the current one any more.
    OtherBranch,
    /// Both the branch and the one it follows have commits of their own.
    Diverged,
    /// The followed branch does not exist any more.
    UpstreamGone,
    /// Changed files keep a rebase from starting.
    LocalChanges,
    /// The remote has commits the pushed branch does not.
    PushRejected,
    /// The remote branch is not the one seen here any more: a force push would lose more.
    RemoteMoved,
    /// A merge asked to only move forward meets branches that have diverged.
    CannotFastForward,
    /// Files are staged: they would end up in the result.
    StagedChanges,
    /// Changed files that commits of a series change too: git would stop halfway.
    ChangedFilesInSeries(Vec<String>),
    /// A merge commit is among several to pick or revert: which side to keep must be asked.
    MergeInSeries,
    /// Going on with the series would pass over the commit it is blocked on.
    SeriesBlocked,
    /// The plan of a rebase cannot run: a squash with nothing under it, or nothing kept.
    InvalidPlan,
    /// The program, and why it does not run.
    CannotRun(String, String),
    /// A tag of that name exists here already.
    TagExists,
    /// The tag is not on the object it was seen on any more.
    TagMoved,
    /// The remote has a tag of that name on another object.
    TagExistsOnRemote,
    /// A worktree folder must be given in full: a relative one depends on where git runs.
    RelativePath(PathBuf),
    /// The branch is checked out in the worktree at this path.
    BranchInOtherWorktree(PathBuf),
    /// The folder of a new worktree holds files already.
    FolderNotEmpty(PathBuf),
    /// The worktree has changed or new files that a removal would lose.
    WorktreeDirty,
    /// The worktree is locked, for this reason (empty when none was given).
    WorktreeLocked(String),
    /// No worktree of the repository is in that folder.
    NoSuchWorktree(PathBuf),
    /// A submodule folder must be inside the repository, given from its top.
    OutsideRepository(String),
    /// A submodule needs the address of the repository to clone.
    EmptyUrl,
    /// The submodule has changed files, or commits no remote has, that a removal would lose.
    SubmoduleDirty(SubmoduleWork),
    /// The folder of a new repository is one already.
    AlreadyRepository(PathBuf),
    /// The key of the SSH server was never accepted on this computer.
    UnknownHost,
    /// The server wants a user name or a password that git does not have.
    MissingCredentials,
}

/// Work in a submodule that only its folder holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubmoduleWork {
    /// Changed, staged or new files.
    pub files: usize,
    /// Commits of its HEAD that no remote branch has.
    pub unpushed: usize,
}

impl SubmoduleWork {
    pub fn is_empty(&self) -> bool {
        self.files == 0 && self.unpushed == 0
    }
}

/// What a push did, by tag or branch name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushReport {
    /// Created or moved on the remote.
    pub sent: Vec<String>,
    /// Already there as they are here.
    pub already: Vec<String>,
    pub deleted: Vec<String>,
    /// Asked to be deleted, but the remote did not have them.
    pub absent: Vec<String>,
}

impl From<GitProblem> for GitFailure {
    fn from(problem: GitProblem) -> Self {
        Self {
            message: format!("{problem:?}"),
            problem: Some(problem),
            ..Default::default()
        }
    }
}

/// What went wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitFailure {
    /// What git says.
    pub message: String,
    /// Files it names, such as the ones a checkout would overwrite.
    pub files: Vec<String>,
    /// The action was done all the same: a hook failed after a checkout, or files are in conflict.
    pub done: bool,
    /// Set when git is not the one that refused.
    pub problem: Option<GitProblem>,
}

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
        self.perform(action, cancelled).map_err(|mut failure| {
            // Git names the address it could not reach, its password included.
            failure.message = without_secrets(&failure.message).into_owned();
            failure
        })
    }

    fn perform(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        check_names(action)?;
        self.check_series(action)?;
        if let GitAction::RebaseInteractive { plan, branches, .. } = action {
            let ids = plan.steps.iter().map(|step| &step.commit);
            let ids = ids.chain(branches.iter().map(|(_, id)| id));
            ids.chain([&plan.base]).try_for_each(check_id)?;
            if !plan.problems().is_empty() {
                return Err(GitProblem::InvalidPlan.into());
            }
        }
        if matches!(action, GitAction::Stage { paths } | GitAction::Unstage { paths } | GitAction::Restore { paths } | GitAction::Clean { paths } | GitAction::TakeVersion { paths, .. } if paths.is_empty())
        {
            return Ok(());
        }
        if let GitAction::StashPush { message, paths } = action
            && !paths.is_empty()
        {
            return self.stash_files(message, paths, cancelled);
        }
        if let GitAction::TakeVersion {
            commit,
            paths,
            replace,
        } = action
        {
            self.check_taken(commit, paths, *replace, cancelled)?;
        }
        if let GitAction::Amend { head, .. } = action
            && self.read(&["rev-parse", "HEAD"]).as_deref() != Some(head.as_str())
        {
            return Err(GitProblem::HeadMoved.into());
        }
        if let GitAction::Pull {
            branch,
            upstream,
            mode,
            stash,
            ..
        } = action
        {
            if !self.is_on(branch) {
                return Err(GitProblem::OtherBranch.into());
            }
            self.launch(self.command().args(action.args()), None, cancelled)?;
            return self.bring(branch, upstream, *mode, *stash);
        }
        if let GitAction::MoveBranch { branch, from, .. } | GitAction::Delete { branch, at: from } =
            action
        {
            let tip = self.read(&[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ]);
            if tip.as_deref() != Some(from.as_str()) {
                return Err(GitProblem::HeadMoved.into());
            }
        }
        if let GitAction::MoveHead { branch, from, .. } = action
            && (!self.is_on(branch)
                || self.read(&["rev-parse", "HEAD"]).as_deref()
                    != from.as_ref().map(CommitId::as_str))
        {
            return Err(GitProblem::HeadMoved.into());
        }
        if let GitAction::UndoTo { branch, from, .. }
        | GitAction::ResetBranch { branch, from, .. }
        | GitAction::UndoReset { branch, from, .. } = action
        {
            let head = self.read(&["rev-parse", "HEAD"]);
            if !self.is_on(branch) || head.as_deref() != Some(from.as_str()) {
                return Err(GitProblem::HeadMoved.into());
            }
        }
        if let GitAction::RestoreBranch {
            branch, upstream, ..
        } = action
        {
            self.launch(self.command().args(action.args()), None, cancelled)?;
            return self.follow_again(branch, upstream.as_ref(), cancelled);
        }
        if let GitAction::UndoReset {
            from,
            to,
            mode,
            kept,
            ..
        } = action
        {
            return self.undo_reset([from, to], *mode, kept, cancelled);
        }
        if let GitAction::Merge {
            commit,
            mode: MergeMode::FastForwardOnly,
            ..
        } = action
        {
            let leads = |from: &str, to: &str| {
                let args = ["merge-base", "--is-ancestor", from, to];
                self.read(&args).is_some()
            };
            let (commit, head) = (commit.as_str(), "HEAD");
            if !leads(commit, head) && !leads(head, commit) {
                return Err(GitProblem::CannotFastForward.into());
            }
        }
        if let GitAction::ResolveWhole {
            path,
            keep: Some(_),
        } = action
        {
            self.launch(self.command().args(action.args()), None, cancelled)?;
            let stage = ["--literal-pathspecs", "add", "--", path];
            return self.launch(self.command().args(stage), None, cancelled);
        }
        if matches!(
            action,
            GitAction::Rebase { .. } | GitAction::RebaseInteractive { .. }
        ) {
            return self.rebase(action, cancelled);
        }
        if matches!(
            action,
            GitAction::PushTag { .. }
                | GitAction::PushTags { .. }
                | GitAction::DeleteRemoteTag { .. }
        ) {
            return self.push_report(action, cancelled).map(drop);
        }
        if let GitAction::UpdateSubmodules { .. }
        | GitAction::AddSubmodule { .. }
        | GitAction::RemoveSubmodule { .. }
        | GitAction::ResolveSubmodule { .. }
        | GitAction::RestoreSubmodule { .. } = action
        {
            return self.submodule(action, cancelled);
        }
        if let GitAction::AddWorktree { path, .. } | GitAction::RemoveWorktree { path, .. } = action
        {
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
            return result;
        }
        match action {
            GitAction::CreateTag { name, .. } | GitAction::RestoreTag { name, .. }
                if self.tag_object(name).is_some() =>
            {
                return Err(GitProblem::TagExists.into());
            }
            GitAction::DeleteTag { name, object }
                if self.tag_object(name).as_deref() != Some(object.as_str()) =>
            {
                return Err(GitProblem::TagMoved.into());
            }
            _ => {}
        }
        let mut command = self.command();
        command.args(action.args());
        if let Some(stash) = action.stash() {
            let Some(number) = self.stash_number(stash) else {
                return Err(GitProblem::StashGone.into());
            };
            command.arg(format!("stash@{{{number}}}"));
        }
        if let GitAction::Push { branch, target } | GitAction::ForcePush { branch, target, .. } =
            action
        {
            if let GitAction::ForcePush { expected, .. } = action {
                // Never plain --force: what the user was shown is what may be replaced.
                let expected = expected.as_ref().map_or("", CommitId::as_str);
                let remote_branch = &target.branch;
                command.arg(format!(
                    "--force-with-lease=refs/heads/{remote_branch}:{expected}"
                ));
            }
            command.arg(&target.remote);
            command.arg(format!("refs/heads/{branch}:refs/heads/{}", target.branch));
        }
        command.args(tag_args(action));
        let conflicts_before = action.may_conflict() && !self.conflicts().is_empty();
        let starts_series = action.commits().len() > 1 && !self.in_series();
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
        let Err(mut failure) = result else {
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
        if is_rejected(&failure.message) {
            match action {
                GitAction::Push { .. } => return Err(GitProblem::PushRejected.into()),
                GitAction::ForcePush { .. } => return Err(GitProblem::RemoteMoved.into()),
                _ => {}
            }
        }
        if let Some(branch) = action.checks_out() {
            failure.done = self.is_on(branch);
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
        Err(failure)
    }

    /// Sends tags, or deletes one on the remote, and says what happened to each.
    pub fn push_report(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<PushReport, GitFailure> {
        check_names(action)?;
        let mut command = self.command();
        command.args(action.args()).args(tag_args(action));
        match self.launch_output(&mut command, None, cancelled, true) {
            Ok(said) => {
                let mut report = push_report(&said[1]);
                // A remote on disk deletes a missing ref with only a warning.
                if said[0].contains("non-existent ref") {
                    report.absent.append(&mut report.deleted);
                }
                Ok(report)
            }
            Err(failure) if is_rejected(&failure.message) => {
                Err(GitProblem::TagExistsOnRemote.into())
            }
            Err(failure) => match action {
                GitAction::DeleteRemoteTag { name, .. }
                    if failure.message.contains("remote ref does not exist") =>
                {
                    Ok(PushReport {
                        absent: vec![name.clone()],
                        ..Default::default()
                    })
                }
                _ => Err(failure),
            },
        }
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
            _ => {}
        }
        Ok(())
    }

    /// Runs a submodule action once Fluxio has checked what git would not.
    fn submodule(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let outside = |path: &str| GitFailure::from(GitProblem::OutsideRepository(path.to_owned()));
        let mut command = self.command();
        command.args(action.args());
        match action {
            GitAction::UpdateSubmodules { paths } => {
                if let Some(path) = paths.iter().find(|path| !is_inside(path)) {
                    return Err(outside(path));
                }
            }
            GitAction::AddSubmodule { url, path, .. } => {
                if url.trim().is_empty() {
                    return Err(GitProblem::EmptyUrl.into());
                }
                if !is_inside(path) {
                    return Err(outside(path));
                }
                let folder = self.root.join(path);
                let full =
                    std::fs::read_dir(&folder).map_or(folder.exists(), |mut f| f.next().is_some());
                if full {
                    return Err(GitProblem::FolderNotEmpty(folder).into());
                }
            }
            GitAction::RemoveSubmodule { path, force } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                let work = self.submodule_work(path);
                if !force && !work.is_empty() {
                    return Err(GitProblem::SubmoduleDirty(work).into());
                }
                self.launch(&mut command, None, cancelled)?;
                let remove = [
                    "--literal-pathspecs",
                    "rm",
                    "--quiet",
                    "--force",
                    "--",
                    path,
                ];
                return self.launch(self.command().args(remove), None, cancelled);
            }
            GitAction::ResolveSubmodule { path, commit } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                command.arg(format!("160000,{commit},{path}"));
            }
            GitAction::RestoreSubmodule { path } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                self.launch(&mut command, None, cancelled)?;
                let gitmodules = ["checkout", "--", ".gitmodules"];
                self.launch(self.command().args(gitmodules), None, cancelled)?;
                let update = ["submodule", "update", "--init", "--", path];
                return self.launch(self.command().args(update), None, cancelled);
            }
            _ => {}
        }
        let mut result = self.launch(&mut command, None, cancelled);
        if let Err(failure) = &mut result {
            failure.files.clear();
        }
        result
    }

    /// What a removal of the submodule at `path` would lose; nothing when it is not cloned.
    pub fn submodule_work(&self, path: &str) -> SubmoduleWork {
        let folder = self.root.join(path);
        // An empty folder would let git find the repository above it.
        if !is_inside(path) || !folder.join(".git").exists() {
            return SubmoduleWork::default();
        }
        let inside = Git {
            root: folder,
            ..self.clone()
        };
        let files = inside.read(&["status", "--porcelain", "--ignore-submodules=none"]);
        let unpushed = inside.read(&["rev-list", "--count", "HEAD", "--not", "--remotes"]);
        SubmoduleWork {
            files: files.map_or(0, |said| said.lines().count()),
            unpushed: unpushed.and_then(|n| n.parse().ok()).unwrap_or(0),
        }
    }

    /// The worktrees as git lists them.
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

    /// Object a tag is on: its tag object, or its commit for a lightweight one.
    fn tag_object(&self, name: &str) -> Option<String> {
        let full_name = format!("refs/tags/{name}");
        self.read(&["rev-parse", "--verify", "--quiet", &full_name])
    }

    /// Runs a command until its end, or until `cancelled` is set.
    fn launch(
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
        process::run(command, input, cancelled, keep, Stop::Kill, |_| {})
    }

    /// Starts a rebase; an interactive one gets its plan through `GIT_SEQUENCE_EDITOR`.
    fn rebase(&self, action: &GitAction, cancelled: &AtomicBool) -> Result<(), GitFailure> {
        let mut command = self.command();
        if let GitAction::RebaseInteractive { plan, branches, .. } = action {
            let todo = self.write_plan(plan, branches).map_err(|err| {
                let program = self.program.display().to_string();
                GitFailure::from(GitProblem::CannotRun(program, err.to_string()))
            })?;
            command.env("GIT_SEQUENCE_EDITOR", format!("cp {}", shell_quote(&todo)));
        }
        command.args(action.args());
        let head = self.read(&["rev-parse", "HEAD"]);
        let branch = self.read(&["symbolic-ref", "--short", "HEAD"]);
        let result = self.launch(&mut command, None, cancelled);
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
        } else if stays && self.has_changes() {
            return Err(GitProblem::LocalChanges.into());
        }
        Err(failure)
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
    fn tidy_rebase(&self) {
        if !self.rebase_running()
            && let Some(dir) = self.rebase_files()
        {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Brings the commits of `upstream` to the current branch; never stopped halfway.
    fn bring(
        &self,
        branch: &str,
        upstream: &str,
        mode: PullMode,
        stash: bool,
    ) -> Result<(), GitFailure> {
        // The branch may have changed during the fetch.
        if !self.is_on(branch) {
            return Err(GitProblem::OtherBranch.into());
        }
        let commit = format!("{upstream}^{{commit}}");
        if self.read(&["rev-parse", "--verify", &commit]).is_none() {
            return Err(GitProblem::UpstreamGone.into());
        }
        let leads = |from: &str, to: &str| {
            let args = ["merge-base", "--is-ancestor", from, to];
            self.read(&args).is_some()
        };
        if leads(upstream, "HEAD") {
            return Ok(());
        }
        let args = match mode {
            PullMode::FastForward if !leads("HEAD", upstream) => {
                return Err(GitProblem::Diverged.into());
            }
            PullMode::FastForward => vec!["merge", "--ff-only", upstream],
            // Whatever the user's settings: the button says what it does.
            PullMode::Merge => vec!["merge", "--ff", "--no-edit", upstream],
            PullMode::Rebase if stash => vec!["rebase", "--autostash", upstream],
            PullMode::Rebase => vec!["rebase", upstream],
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
        } else if mode == PullMode::Rebase && self.stays(branch, head) && self.has_changes() {
            // Git says it in the user's language; the files can be put aside.
            return Err(GitProblem::LocalChanges.into());
        }
        Err(failure)
    }

    /// Whether `branch` is still checked out, on `head`: nothing was started.
    fn stays(&self, branch: &str, head: Option<String>) -> bool {
        self.is_on(branch) && self.read(&["rev-parse", "HEAD"]) == head
    }

    /// Whether files git follows are changed, staged or not.
    fn has_changes(&self) -> bool {
        let args = [
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--ignore-submodules",
        ];
        self.read(&args).is_some_and(|said| !said.is_empty())
    }

    fn is_on(&self, branch: &str) -> bool {
        self.read(&["symbolic-ref", "HEAD"]) == Some(format!("refs/heads/{branch}"))
    }

    fn stash_number(&self, stash: &CommitId) -> Option<usize> {
        let list = self.read(&["stash", "list", "--format=%H"])?;
        list.lines().position(|id| id == stash.as_str())
    }

    /// Files a merge left for the user to resolve.
    fn conflicts(&self) -> Vec<String> {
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

    pub(crate) fn command(&self) -> Command {
        process::git(&self.program, &self.env, &self.root)
    }
}

/// Whether a path given from the top of the repository stays inside it.
fn is_inside(path: &str) -> bool {
    let path = Path::new(path);
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Refuses names and ids git could read as options, before anything runs.
pub(crate) fn check_names(action: &GitAction) -> Result<(), GitFailure> {
    // A repository can hold any name: one like an option must not reach git.
    if let Some(name) = action.names().iter().find(|name| !is_branch_name(name)) {
        return Err(GitProblem::InvalidName(name.to_string()).into());
    }
    action.commits().iter().try_for_each(check_id)
}

/// Refuses an id git could read as an option.
pub(crate) fn check_id(id: &CommitId) -> Result<(), GitFailure> {
    match is_commit_id(id) {
        true => Ok(()),
        false => Err(GitProblem::InvalidName(id.to_string()).into()),
    }
}

/// Arguments of a tag action that come after its fixed ones: always the full name of the tag.
fn tag_args(action: &GitAction) -> Vec<String> {
    let full = |name: &str| format!("refs/tags/{name}");
    match action {
        GitAction::DeleteTag { name, object } => vec![full(name), object.to_string()],
        GitAction::RestoreTag { name, object } => {
            vec![full(name), object.to_string(), String::new()]
        }
        GitAction::PushTag { name, remote } => {
            vec![remote.clone(), format!("{}:{}", full(name), full(name))]
        }
        GitAction::DeleteRemoteTag { name, remote } => vec![remote.clone(), full(name)],
        _ => Vec::new(),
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

/// Reads the lines of `git push --porcelain`: a flag, a tab, `from:to`, a tab, a summary.
fn push_report(output: &str) -> PushReport {
    let mut report = PushReport::default();
    for line in output.lines() {
        let mut parts = line.split('\t');
        let (Some(flag), Some(refs)) = (parts.next(), parts.next()) else {
            continue;
        };
        let to = refs.rsplit(':').next().unwrap_or(refs);
        let name = short_ref(to).to_owned();
        match flag {
            "*" | "+" | " " => report.sent.push(name),
            "=" => report.already.push(name),
            "-" => report.deleted.push(name),
            _ => {}
        }
    }
    report
}

/// A ref name without `refs/tags/` or `refs/heads/`.
fn short_ref(full_name: &str) -> &str {
    ["refs/tags/", "refs/heads/"]
        .iter()
        .find_map(|prefix| full_name.strip_prefix(prefix))
        .unwrap_or(full_name)
}

/// Whether a push was refused for the commits it would lose; these words are never translated.
fn is_rejected(message: &str) -> bool {
    let refused = |line: &str| line.starts_with("!\t") && line.contains("\t[rejected]");
    message.lines().any(refused)
}

/// Whether this is a full hexadecimal object id, never read as an option.
fn is_commit_id(id: &CommitId) -> bool {
    let id = id.as_str();
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether git accepts this name for a branch.
pub fn is_branch_name(name: &str) -> bool {
    let valid = gix::validate::reference::name_partial(name.into()).is_ok();
    valid && !name.starts_with('-') && name != "HEAD"
}
