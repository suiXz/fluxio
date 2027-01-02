use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::commit::{Commit, CommitDetails, CommitId};
use crate::conflict::{ConflictFile, Conflicts};
use crate::diff::{
    ChangeArea, DiffLine, FileBlame, FileChange, FileDiff, FileRevision, RevertedLines,
    WithoutLines, WorkingChanges,
};
use crate::gitflow::GitFlow;
use crate::history::History;
use crate::hooks::HookSet;
use crate::message_template::MessageTemplate;
use crate::operation::Operation;
use crate::rebase::RebasePlan;
use crate::reflog::ReflogEntry;
use crate::refs::{GitRef, Head, Remote, TagInfo, Tracking};
use crate::sparse::SparseTree;
use crate::submodule::{Submodule, SubmoduleLog};
use crate::tree::{FileContent, TreeEntry};
use crate::versions::{DiffSource, FileVersions};
use crate::worktree::Worktree;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("commit {0} not found")]
    CommitNotFound(CommitId),
    #[error("{path} is not changed in commit {commit}")]
    FileNotInCommit { commit: CommitId, path: String },
    #[error("{0} has no uncommitted change")]
    FileUnchanged(String),
    #[error("{0} has changed since it was shown")]
    FileChanged(String),
    #[error("{0} is not in conflict")]
    NotInConflict(String),
    #[error("{0} can only be taken as a whole")]
    NotSplittable(String),
    /// A merge sits between the commit and HEAD.
    #[error("merge commit {0} is in the range")]
    MergeInRange(CommitId),
    #[error("commit {0} is not under HEAD")]
    NotAncestor(CommitId),
    /// Files that the clone left on the server have to come first; `files` are their ids.
    #[error("{} files are still on the server: {why}", .files.len())]
    NotReceived {
        files: Vec<String>,
        /// Why they did not come, once this was tried.
        why: String,
    },
    #[error("git backend error: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Reads commits one by one, long after the history was.
pub trait CommitTexts: Send + Sync {
    /// The commits in the same order, with all their parents.
    fn read(&self, ids: &[CommitId]) -> Vec<Result<Commit, ReadError>>;
}

/// Read-only access to a repository; implemented by the git adapter.
pub trait RepositoryReader: Send + Sync {
    fn head(&self) -> Result<Head, ReadError>;
    fn refs(&self) -> Result<Vec<GitRef>, ReadError>;
    /// Every tag with what its object says, sorted by name.
    fn tags(&self) -> Result<Vec<TagInfo>, ReadError> {
        Ok(Vec::new())
    }
    /// Every worktree of the repository, the main one first, then by path.
    fn worktrees(&self) -> Result<Vec<Worktree>, ReadError> {
        Ok(Vec::new())
    }
    /// Every submodule the repository declares, by path.
    fn submodules(&self) -> Result<Vec<Submodule>, ReadError> {
        Ok(Vec::new())
    }
    /// Commits between two commits of the submodule at `path`; none when it lacks one of them.
    fn submodule_log(
        &self,
        _path: &str,
        _from: &CommitId,
        _to: &CommitId,
    ) -> Result<Option<SubmoduleLog>, ReadError> {
        Ok(None)
    }
    /// Moves of `HEAD` or of a branch (`main`, `origin/main`), newest first; `None` when git
    /// keeps no reflog for it.
    fn reflog(&self, name: &str) -> Result<Option<Vec<ReflogEntry>>, ReadError> {
        let _ = name;
        Ok(None)
    }
    /// `HEAD`, then the local branches, then the remote ones, each only if it has a reflog.
    fn reflog_names(&self) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
    /// Path of every file git follows, sorted; submodules are left out.
    fn tracked_files(&self) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
    /// One entry per local branch.
    fn tracking(&self) -> Result<Vec<Tracking>, ReadError>;
    /// The remotes of the settings, by name.
    fn remotes(&self) -> Result<Vec<Remote>, ReadError> {
        Ok(Vec::new())
    }
    /// The settings of GitFlow; nothing while the repository is not prepared for it.
    fn git_flow(&self) -> Option<GitFlow> {
        None
    }
    /// The versions of a file a merge or a rebase left in conflict.
    fn conflict(&self, path: &str) -> Result<ConflictFile, ReadError>;
    /// Every file in conflict at once; their sides are told even when none is left.
    fn conflicts(&self) -> Result<Conflicts, ReadError> {
        Ok(Conflicts::default())
    }
    /// The merge or rebase waiting for the user, if any.
    fn operation(&self) -> Result<Option<Operation>, ReadError>;
    /// Every commit that HEAD, a ref or a stash reaches; the stashes have a single parent.
    fn history(&self) -> Result<History, ReadError>;
    /// The same as `history`, without reading again the commits of `known`, what it gave before.
    fn history_knowing(&self, _known: &History) -> Result<History, ReadError> {
        self.history()
    }
    /// The same, and tells `first` of the most recent commits, once at most, when the whole takes
    /// long to read.
    fn history_in_two_times(
        &self,
        known: Option<&History>,
        _first: &mut dyn FnMut(History),
    ) -> Result<History, ReadError> {
        match known {
            Some(known) => self.history_knowing(known),
            None => self.history(),
        }
    }
    /// Reads what the commits of the history say.
    fn texts(&self) -> Arc<dyn CommitTexts>;
    /// The whole history with its texts: a long one takes time and memory.
    fn commits(&self) -> Result<Vec<Commit>, ReadError> {
        let history = self.history()?;
        let ids: Vec<CommitId> = (0..history.len()).map(|row| history.id(row)).collect();
        let commits = self.texts().read(&ids).into_iter().enumerate();
        commits
            .map(|(row, commit)| {
                let parents = history.parents(row).iter();
                Ok(Commit {
                    parents: parents.map(|n| history.id(*n as usize)).collect(),
                    ..commit?
                })
            })
            .collect()
    }
    /// Whether the start of the history was never received.
    fn is_shallow(&self) -> bool {
        false
    }
    /// The folders that are not on the disk; nothing when all are.
    fn sparse_tree(&self) -> Result<Option<SparseTree>, ReadError> {
        Ok(None)
    }
    /// Path of every file and submodule that git follows, on the disk or not.
    fn all_paths(&self) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
    /// The commits of `ids` whose whole message contains `lowercase`, whatever its case; ends early
    /// once `cancelled` is set.
    fn find_in_messages(
        &self,
        _ids: &[CommitId],
        _lowercase: &str,
        _cancelled: &AtomicBool,
    ) -> Result<Vec<CommitId>, ReadError> {
        Ok(Vec::new())
    }
    /// Changes compared to the first parent (an empty tree for a root commit), sorted by path.
    fn commit_details(&self, id: &CommitId) -> Result<CommitDetails, ReadError>;
    /// Diff of one file of the commit, by its new path.
    fn file_diff(&self, id: &CommitId, path: &str) -> Result<FileDiff, ReadError>;
    /// Changes from the tree of `base` to the tree of `target`, sorted by path.
    fn compare(&self, base: &CommitId, target: &CommitId) -> Result<Vec<FileChange>, ReadError>;
    /// Diff of one file between two commits, by its path in `target`.
    fn compare_file_diff(
        &self,
        base: &CommitId,
        target: &CommitId,
        path: &str,
    ) -> Result<FileDiff, ReadError>;
    /// Changes from the tree of `from` to the files on disk, staged or not, sorted by path; the
    /// other way round when `backwards` is set.
    fn compare_with_now(
        &self,
        _from: &CommitId,
        _backwards: bool,
    ) -> Result<Vec<FileChange>, ReadError> {
        Ok(Vec::new())
    }
    /// Diff of one file between a commit and the disk, by the path that `compare_with_now` gives.
    fn compare_with_now_file_diff(
        &self,
        _from: &CommitId,
        _backwards: bool,
        path: &str,
    ) -> Result<FileDiff, ReadError> {
        Err(ReadError::FileUnchanged(path.to_owned()))
    }
    /// Commits that changed a file, newest first, following its renames: those of the current
    /// branch, and those before `from`, where the file is named `path`.
    fn file_history(&self, from: &CommitId, path: &str) -> Result<Vec<FileRevision>, ReadError>;
    /// Who last changed each line of a file, as of commit `id`; a file that `id` deletes is read
    /// as it was just before.
    fn blame(&self, id: &CommitId, path: &str) -> Result<FileBlame, ReadError>;
    /// The hooks of this repository, on or off.
    fn hooks(&self) -> HookSet {
        HookSet::default()
    }
    /// Names of the hooks that git runs here, but the ones that only call Git LFS.
    fn active_hooks(&self) -> Vec<String> {
        Vec::new()
    }
    /// The text that the message of a commit starts from.
    fn message_template(&self) -> MessageTemplate {
        MessageTemplate::default()
    }
    /// What a folder of a commit holds, its folders first; the root when `folder` is empty.
    fn commit_folder(&self, _id: &CommitId, _folder: &str) -> Result<Vec<TreeEntry>, ReadError> {
        Ok(Vec::new())
    }
    /// Path of every file of a commit, sorted; submodules are left out.
    fn commit_files(&self, _id: &CommitId) -> Result<Vec<String>, ReadError> {
        Ok(Vec::new())
    }
    /// A file as it is in a commit, whether that commit changed it or not.
    fn file_content(&self, id: &CommitId, path: &str) -> Result<FileContent, ReadError> {
        Err(ReadError::FileNotInCommit {
            commit: id.clone(),
            path: path.to_owned(),
        })
    }
    /// The commits after `base` up to HEAD, newest first, all picked; refused across a merge.
    fn rebase_plan(&self, base: &CommitId) -> Result<RebasePlan, ReadError>;
    /// Asks what the readings of files need only once, and that may take seconds.
    fn get_ready(&self) {}
    /// What is not committed yet; nothing in a bare repository.
    fn working_changes(&self) -> Result<WorkingChanges, ReadError>;
    /// Diff of one uncommitted file: from the index to the disk, or from HEAD to the index.
    fn working_file_diff(&self, area: ChangeArea, path: &str) -> Result<FileDiff, ReadError>;
    /// Both versions of a file that a diff compares, whole.
    fn file_versions(&self, _source: &DiffSource, _path: &str) -> Result<FileVersions, ReadError> {
        Ok(FileVersions::default())
    }
    /// Patch for the index that moves only some lines of a file out of `area`, given as its diff
    /// shows them: as it is to stage them, in reverse to unstage them. `None` for the whole change.
    fn partial_patch(
        &self,
        area: ChangeArea,
        path: &str,
        selected: &[DiffLine],
    ) -> Result<Option<Vec<u8>>, ReadError>;
    /// A file on disk without some lines of its diff that is not staged, given as that diff shows
    /// them. `None` when git has to put the whole file back.
    fn without_lines(
        &self,
        path: &str,
        selected: &[DiffLine],
    ) -> Result<Option<WithoutLines>, ReadError>;
    /// The file as it is now without some lines that a commit changed, given as its diff shows them.
    fn revert_lines(
        &self,
        _id: &CommitId,
        path: &str,
        _selected: &[DiffLine],
    ) -> Result<RevertedLines, ReadError> {
        Err(ReadError::NotSplittable(path.to_owned()))
    }
}
