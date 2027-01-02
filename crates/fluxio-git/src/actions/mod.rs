//! Acts on a repository with the user's own git, as a command typed in a terminal would.
//!
//! A new action starts in `GitAction`: the compiler then asks for what it is (`facts`), its
//! command (`args`) and the way it goes (`run`).

mod args;
mod checks;
mod facts;
mod failure;
pub(crate) mod large_files;
mod merge;
mod pull;
mod push;
mod rebase;
mod run;
mod squash;
mod submodule;
mod worktree;

use std::path::PathBuf;

use fluxio_core::{CommitId, GitFlow, OperationKind, PushTarget, RebasePlan, WithoutLines};

pub use checks::is_branch_name;
pub(crate) use checks::{check_id, check_names};
pub use failure::{GitFailure, GitProblem};
pub use merge::MergeMode;
pub use pull::PullMode;
pub use push::PushReport;
pub(crate) use push::is_rejected;
pub use run::Git;
pub(crate) use squash::joined as squashed_branch;
pub use submodule::SubmoduleWork;
pub use worktree::WorktreeTarget;

use crate::delete_branches::BranchAt;
use crate::discard::{Discarded, DiscardedPart};
use crate::finish_flow::{FinishFlow, FinishedFlow};
use crate::local_merges::Accepted;
use crate::patch::{PatchOf, PatchTo};
use crate::patch_apply::PatchText;
use crate::reset::{Followed, Kept, ResetMode};

/// A version of a file in conflict, as git numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitStage {
    Ours,
    Theirs,
}

/// How many older commits come at once.
pub const DEEPER: &str = "50";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAction {
    // Branches.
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
    /// Deletes branches one after the other, here or on remotes; the ones that cannot be are told.
    DeleteBranches {
        branches: Vec<BranchAt>,
    },
    /// Creates them again where they were.
    RestoreBranches {
        branches: Vec<BranchAt>,
    },
    /// Creates again a branch deleted on `at`, with what it followed.
    RestoreBranch {
        branch: String,
        at: CommitId,
        upstream: Option<Followed>,
    },
    /// Makes a branch follow this remote one, named in full, or none.
    SetUpstream {
        branch: String,
        upstream: Option<String>,
    },
    /// Deletes a branch of a remote, still on `expected`; one the remote does not have is no failure.
    DeleteRemoteBranch {
        name: String,
        remote: String,
        expected: CommitId,
    },
    /// Sends again a branch deleted on a remote; refused once somebody has made it again.
    RestoreRemoteBranch {
        name: String,
        remote: String,
        at: CommitId,
    },
    /// Puts back `branch`, not the current one, from `from` to `to`; refused once it has moved.
    MoveBranch {
        branch: String,
        from: CommitId,
        to: CommitId,
    },

    // Where the current branch is.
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
        kept: Box<Kept>,
    },

    // Remotes.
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
    /// Reads one remote again, or all of them; the local branches and the files do not change.
    Fetch {
        remote: Option<String>,
    },
    /// Receives older commits from a remote, in a repository that has only the last ones: the next
    /// `DEEPER`, or all of them.
    Deepen {
        remote: String,
        whole: bool,
    },
    /// Keeps only these folders on the disk, with the files of the root; all of them when none is
    /// given.
    ChooseFolders {
        folders: Option<Vec<String>>,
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
        /// What may be lost in the merges that were never sent: anything else is asked first.
        accepted: Accepted,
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

    // GitFlow.
    /// Writes the settings of GitFlow in this repository, and makes its branches if needed.
    PrepareFlow {
        flow: GitFlow,
    },
    /// Merges a branch where it belongs, tags it and deletes it: all of it or nothing, unless a
    /// conflict stops it halfway. `run_keeping` gives what undoes it.
    FinishFlow(Box<FinishFlow>),
    /// Puts everything back as it was before a branch was finished; refused once one of the
    /// branches has moved.
    UndoFlow(Box<FinishedFlow>),

    // Files and commits.
    /// Puts files in the index as they are on disk, deleted ones included.
    Stage {
        paths: Vec<String>,
    },
    /// Puts files back in the index as they are in HEAD; the disk does not change.
    Unstage {
        paths: Vec<String>,
    },
    /// Puts files on disk back as they are in the index, and deletes new ones: git leaves the ones
    /// it already follows, and the ignored ones.
    Discard {
        changed: Vec<String>,
        new: Vec<String>,
        /// Of these, the ones too large to be brought back.
        unkept: Vec<String>,
    },
    /// Puts on disk a file without some of its changed lines, as long as nobody wrote it since.
    DiscardLines {
        path: String,
        content: WithoutLines,
        part: DiscardedPart,
    },
    /// Puts on disk a file without some lines that a commit changed, as long as nobody wrote it since.
    RevertLines {
        path: String,
        content: WithoutLines,
        part: DiscardedPart,
    },
    /// Brings back what was discarded, beside what was changed since.
    BringBack {
        files: Vec<Discarded>,
    },
    /// Applies a patch to the index alone; git refuses one that does not match.
    Patch {
        patch: Vec<u8>,
        reverse: bool,
    },
    /// Puts files on disk as they are in a commit, not staged. Refused, unless `replace`, when
    /// they have changes that no commit has.
    TakeVersion {
        commit: CommitId,
        paths: Vec<String>,
        replace: bool,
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

    // Stashes.
    /// Puts files aside, new ones included: these ones alone, or every one but the ignored files
    /// when `paths` is empty.
    StashPush {
        message: String,
        paths: Vec<String>,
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
    /// Merges files of a stash with the ones on disk; the stash stays.
    TakeFromStash {
        stash: CommitId,
        paths: Vec<String>,
    },
    /// Applies a patch.
    ApplyPatch {
        patch: PatchText,
        /// How many it makes; none to only change the files.
        commits: usize,
    },
    /// Takes the changes of a patch out of the files.
    TakePatchBack {
        patch: PatchText,
    },
    /// Writes changes in a patch.
    ExportPatch {
        what: PatchOf,
        to: PatchTo,
    },
    /// Writes a file of a commit somewhere else, as a checkout would.
    SaveCopy {
        commit: CommitId,
        path: String,
        to: PathBuf,
    },
    /// Gives a stash another name; it keeps its place in the list.
    RenameStash {
        stash: CommitId,
        name: String,
    },
    /// Lists a dropped stash again, first.
    RestoreStash {
        stash: CommitId,
        message: String,
    },

    // Commits brought from elsewhere, which can stop on a conflict.
    /// Applies the changes of commits on the current branch, in this order, each as a new commit.
    /// A merge commit goes alone, with the number of the parent its changes are taken against.
    CherryPick {
        commits: Vec<CommitId>,
        mainline: Option<u8>,
    },
    /// Undoes the changes of commits, in this order, each with a new commit; a merge commit goes
    /// alone, against the parent given.
    Revert {
        commits: Vec<CommitId>,
        mainline: Option<u8>,
    },
    /// Joins a commit to the current branch; `message` is the one of the merge commit, if any,
    /// or of the only commit.
    Merge {
        commit: CommitId,
        mode: MergeMode,
        message: String,
    },
    /// Replays the current branch on `onto`, every commit as it is.
    Rebase {
        onto: CommitId,
        autostash: bool,
    },
    /// Replays the current branch on `onto` as the plan says; `branches` are moved along with
    /// the commits they are on; `autostash` puts the changed files aside meanwhile.
    RebaseInteractive {
        onto: CommitId,
        plan: RebasePlan,
        branches: Vec<(String, CommitId)>,
        autostash: bool,
    },
    /// Resolves files in conflict: `keep` with one whole version, `delete` by deleting them.
    ResolveWhole {
        stage: GitStage,
        keep: Vec<String>,
        delete: Vec<String>,
    },
    /// Puts resolved files back as the merge had left them, as long as git remembers it.
    Unresolve {
        paths: Vec<String>,
    },
    /// Goes on with an operation once its conflicts are resolved and staged.
    Continue(OperationKind),
    /// Drops the commit a rebase, cherry-pick or revert stopped on, and goes on.
    SkipCommit(OperationKind),
    /// Commits a cherry-pick that has become empty, as it is.
    KeepEmpty,
    /// Stops an operation and puts everything back as it was before.
    Abort(OperationKind),

    // Tags.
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
    /// Checks out a commit on no branch; `tag` is how it is shown, a tag or a short id.
    Detach {
        tag: String,
        at: CommitId,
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
    /// Deletes a tag on the remote; one the remote does not have is no failure.
    DeleteRemoteTag {
        name: String,
        remote: String,
    },

    // Worktrees.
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
    /// Keeps git from deleting a worktree or forgetting it, for a reason that may be empty.
    LockWorktree {
        path: PathBuf,
        reason: String,
    },
    UnlockWorktree {
        path: PathBuf,
    },
    /// Forgets the worktrees whose folder does not exist any more.
    PruneWorktrees,

    // Git LFS.
    /// Gets the large files of the current commit that are not there yet.
    PullLargeFiles,
    /// Gets some versions of a file, from what git has in their place.
    DownloadLargeFile {
        path: String,
        pointers: Vec<Vec<u8>>,
    },
    /// Sends large files that a push went without; `in_hook` first makes the `pre-push` hook of
    /// the user call Git LFS.
    SendLargeFiles {
        remote: String,
        ids: Vec<String>,
        in_hook: bool,
    },

    // Submodules.
    /// Clones `url` in `path`, a folder of the repository that is missing or empty, and stages it.
    AddSubmodule {
        url: String,
        path: String,
        branch: Option<String>,
    },
    /// Clones the submodules not cloned yet and checks out the commit the repository expects,
    /// nested ones included; every submodule when `paths` is empty.
    UpdateSubmodules {
        paths: Vec<String>,
    },
    /// Copies the URLs of `.gitmodules` to the settings, after one of them has changed.
    SyncSubmodules,
    /// Takes a submodule out of the repository and deletes its folder; refused when work would be
    /// lost, unless `force`.
    RemoveSubmodule {
        path: String,
        force: bool,
    },
    /// Brings back a submodule removed and not committed, from the clone git keeps.
    RestoreSubmodule {
        path: String,
    },
    /// Resolves a submodule in conflict with this commit.
    ResolveSubmodule {
        path: String,
        commit: CommitId,
    },
}
