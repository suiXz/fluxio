//! What can go wrong with an action.

use std::path::PathBuf;

use super::SubmoduleWork;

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
