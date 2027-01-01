//! What can go wrong with an action.

use std::path::PathBuf;

use super::SubmoduleWork;
use crate::hook_run::FailedHook;
use crate::large_files::LeftOut;
use crate::local_merges::AtStake;
use crate::server::Server;
use crate::signing::SigningProblem;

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

impl GitFailure {
    /// The words of git, if it had any: a problem seen by Fluxio itself has none.
    pub fn said(&self) -> &str {
        match &self.problem {
            Some(problem) if self.message == format!("{problem:?}") => "",
            _ => &self.message,
        }
    }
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

/// A problem seen by Fluxio itself, for the interface to say in its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitProblem {
    /// A hook of the repository did not end well.
    Hook(Box<FailedHook>),
    InvalidName(String),
    /// The commit to amend is not the last one any more.
    HeadMoved,
    /// Files were staged since the reset to undo: its undo would lose them.
    IndexChanged,
    /// Files changed again since they were erased: bringing them back would lose that.
    ChangedSince(Vec<String>),
    /// Files changed on the same lines since they were discarded.
    DiscardedSince(Vec<String>),
    /// The file was written while the lines to discard were being chosen.
    WrittenMeanwhile,
    /// New files, not shown before, that a hard reset would replace for good.
    FilesInTheWay(Vec<String>),
    /// Files added without their content: git cannot put them aside.
    IntentToAdd(Vec<String>),
    StashGone,
    /// Git has no version left of this file, resolved before or never in conflict.
    ConflictForgotten(String),
    /// The files to put aside have no change any more.
    NothingToStash,
    /// Files to put aside whose changes a stash would lose: they are only staged, or in conflict.
    CannotStash(Vec<String>),
    /// Files to take from a commit have changes that no commit has.
    ChangedHere(Vec<String>),
    /// The commit does not have these files.
    NotInCommit(Vec<String>),
    /// New files whose names are already taken on disk.
    AlreadyThere(Vec<String>),
    /// A folder stands where a file has to be, or the other way round.
    NameTaken(Vec<String>),
    /// The files are in the stash, but what was staged of them still is.
    StashedButStaged,
    /// Files in conflict have no version to put in a patch.
    PatchInConflict,
    /// A patch has bytes that are not text: the clipboard would change them.
    PatchNotText,
    /// Not a patch, or one without any change.
    PatchUnreadable,
    /// Files that a patch changes have changes that no commit has.
    PatchOverChanges(Vec<String>),
    /// The files here are too different from the ones of the patch.
    PatchDoesNotFit,
    /// Several commits of a patch are in conflict on the same file: they are resolved in turn.
    PatchOneByOne,
    /// Files that a patch changed are not as it left them any more.
    PatchChangedSince,
    /// One side of the conflict has no file, or not a plain one: a merge tool has nothing to show.
    NotForMergeTool,
    /// There is no such branch, here or on a remote.
    NoBranch(String),
    /// Changed files keep a branch of GitFlow from being finished.
    ChangesFirst,
    /// Commits were made since a branch was finished: nothing goes back.
    FlowMoved,
    /// The branch to pull is not the current one any more.
    OtherBranch,
    /// Both the branch and the one it follows have commits of their own.
    Diverged {
        /// Commits here are merges, which a rebase can keep.
        has_merges: bool,
    },
    /// Nothing was changed: the rebase would lose this.
    MergesAtStake(Box<AtStake>),
    /// The followed branch does not exist any more.
    UpstreamGone,
    /// Changed files keep a rebase from starting.
    LocalChanges,
    /// Old files that the clone left on the server are needed, and git could not get them.
    FilesNotReceived,
    /// The remote has commits the pushed branch does not.
    PushRejected,
    /// The remote branch is not the one seen here any more: a force push would lose more.
    RemoteMoved,
    /// The remote branch to delete has commits never seen here.
    DeletedMoved,
    /// Somebody has made again the remote branch to bring back.
    BranchOnRemote,
    /// A merge asked to only move forward meets branches that have diverged.
    CannotFastForward,
    /// The branch to join brings no change.
    NothingToMerge,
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
    /// What was to be signed is not.
    CannotSign(SigningProblem),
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
    /// The server refuses the name of the user, or the password or token that goes with it.
    LoginRefused(Server),
    /// The server knows the user, who may not read the repository, or may not write there.
    NotAllowed {
        server: Server,
        writes: bool,
    },
    /// The server has no such repository, or does not show it to this user.
    NotOnServer(Server),
    /// The server does not answer.
    Unreachable(Server),
    /// The SSH server accepts no key of the user, nor the password when it takes one.
    KeyRefused {
        server: Server,
        by_password: bool,
    },
    /// The key of the SSH server is not the one known on this computer.
    KeyChanged(Server),
    /// Large files that did not come; `missing` when the server does not have them.
    LargeFilesLeftOut {
        files: Vec<String>,
        missing: bool,
    },
    /// A push went without its large files, as the `pre-push` hook of the user does not call Git
    /// LFS; `can_add` when the line that does can be added.
    LargeFilesNotSent {
        remote: String,
        /// The id and the path of each.
        files: Vec<(String, String)>,
        can_add: bool,
    },
    /// The passphrase does not open the SSH key that signs.
    WrongPassphrase,
}

impl GitProblem {
    /// What to say of the large files that a command went on without.
    pub(crate) fn of_left_out(files: Vec<LeftOut>) -> Self {
        GitProblem::LargeFilesLeftOut {
            missing: files.iter().all(|file| file.is_missing),
            files: files.into_iter().map(|file| file.path).collect(),
        }
    }

    /// The server that did not do what was asked.
    pub fn server(&self) -> Option<&Server> {
        match self {
            GitProblem::Unreachable(server)
            | GitProblem::KeyChanged(server)
            | GitProblem::KeyRefused { server, .. } => Some(server),
            _ => self.refusing_server(),
        }
    }

    /// The server that knows who asks, or not, and refused.
    pub fn refusing_server(&self) -> Option<&Server> {
        match self {
            GitProblem::LoginRefused(server)
            | GitProblem::NotAllowed { server, .. }
            | GitProblem::NotOnServer(server) => Some(server),
            _ => None,
        }
    }
}
