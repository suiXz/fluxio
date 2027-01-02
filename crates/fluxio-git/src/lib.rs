//! Git repository reading for Fluxio, backed by gitoxide.

pub mod actions;
pub mod ask;
mod blame;
mod commit_files;
pub mod commit_graph;
mod conflict;
mod convert;
pub mod create;
pub mod cumulative;
pub mod delete_branches;
mod diff;
pub mod discard;
pub mod edit_file;
pub mod external_tools;
mod files;
pub mod finish_flow;
mod foresee;
pub mod gitflow;
mod history;
pub mod hook_run;
pub mod hooks;
mod host;
pub mod identity;
pub mod ignore;
mod ignored;
pub mod journal;
pub mod large_files;
mod lfs;
pub mod lfs_track;
pub mod local_merges;
pub mod message_template;
mod now;
pub mod on_demand;
mod operation;
mod partial_stash;
pub mod patch;
pub mod patch_apply;
mod process;
pub mod profile;
pub mod programs;
mod prune;
pub mod quiet_fetch;
mod rebase;
mod reflog;
mod refs;
pub mod rehearsal;
mod rename_stash;
pub mod reset;
mod revert_lines;
pub mod rules;
mod save_copy;
pub mod search;
mod series;
pub mod server;
pub mod share_hooks;
pub mod signature;
pub mod signing;
pub mod sparse;
pub mod ssh_keys;
mod submodule;
mod take_from_stash;
mod take_version;
pub mod three_way;
mod track;
mod tracking;
pub mod try_hook;
pub mod unresolve;
mod versions;
mod walk;
mod watched_folders;
mod watcher;
mod without_lines;
mod working;
mod worktree;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub use host::canonical;
use programs::TerminalEnv;
pub use submodule::is_submodule_folder;
pub use walk::FirstPart;
pub use watcher::{RepoChange, RepositoryWatcher, WatchError};

use fluxio_core::{
    ChangeArea, CommitDetails, CommitId, CommitTexts, ConflictFile, Conflicts, DiffLine,
    DiffSource, FileBlame, FileChange, FileContent, FileDiff, FileRevision, FileVersions, GitFlow,
    GitRef, Head, History, HookSet, MessageTemplate, Operation, ReadError, RebasePlan, ReflogEntry,
    Remote, RepositoryReader, RevertedLines, SparseTree, Submodule, SubmoduleLog, TagInfo,
    Tracking, TreeEntry, WithoutLines, WorkingChanges, Worktree,
};

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("no git repository found at or above {0}")]
    NotARepository(PathBuf),
    #[error(transparent)]
    Other(Box<dyn std::error::Error + Send + Sync>),
}

/// A repository opened read-only; cheap to share between threads.
pub struct GixRepository {
    repo: gix::ThreadSafeRepository,
    /// Given by a test; otherwise asked when a filter has to run.
    terminal: Option<TerminalEnv>,
    first_part: FirstPart,
}

impl GixRepository {
    /// Opened again: the settings are only read at the opening, and git changes them.
    fn reopened(&self) -> Result<gix::Repository, ReadError> {
        gix::open(self.repo.git_dir()).map_err(convert::backend)
    }

    /// Searches upward from `path` for a repository.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        // Absolute paths keep git_dir and common_dir valid whatever the current directory.
        let absolute = host::canonical(path).unwrap_or_else(|_| path.to_path_buf());
        match gix::ThreadSafeRepository::discover(&absolute) {
            Ok(repo) => Ok(Self {
                repo,
                terminal: None,
                first_part: FirstPart::default(),
            }),
            Err(err) if err.is_not_found() => Err(OpenError::NotARepository(path.to_path_buf())),
            Err(err) => Err(OpenError::Other(Box::new(err))),
        }
    }

    /// Runs the user's filters with this environment rather than with the terminal's.
    pub fn with_terminal_env(mut self, env: TerminalEnv) -> Self {
        self.terminal = Some(env);
        self
    }

    /// Gives the most recent commits at another time than usual.
    pub fn with_first_part(mut self, part: FirstPart) -> Self {
        self.first_part = part;
        self
    }

    /// Top folder of the repository: its work tree, or the git directory of a bare repository.
    pub fn root(&self) -> PathBuf {
        let root = self.repo.work_dir().unwrap_or_else(|| self.repo.git_dir());
        host::canonical(root).unwrap_or_else(|_| root.to_path_buf())
    }

    /// Folder of the files; none in a bare repository.
    pub fn work_tree(&self) -> Option<PathBuf> {
        self.repo.work_dir().map(Path::to_path_buf)
    }

    /// Per-worktree git directory (holds HEAD).
    pub fn git_dir(&self) -> PathBuf {
        self.repo.git_dir().to_path_buf()
    }

    /// Directory shared by all worktrees (holds refs); same as `git_dir` outside worktrees.
    pub fn common_dir(&self) -> PathBuf {
        let dir = self.repo.to_thread_local().common_dir().to_path_buf();
        host::canonical(&dir).unwrap_or(dir)
    }

    fn terminal(&self) -> TerminalEnv {
        let known = self.terminal.clone();
        known.unwrap_or_else(programs::terminal_env)
    }

    fn local(&self) -> gix::Repository {
        self.repo.to_thread_local()
    }
}

impl RepositoryReader for GixRepository {
    fn head(&self) -> Result<Head, ReadError> {
        refs::head(&self.local())
    }

    fn refs(&self) -> Result<Vec<GitRef>, ReadError> {
        refs::refs(&self.local())
    }

    fn tags(&self) -> Result<Vec<TagInfo>, ReadError> {
        refs::tags(&self.local())
    }

    fn worktrees(&self) -> Result<Vec<Worktree>, ReadError> {
        worktree::worktrees(&self.local())
    }

    fn submodules(&self) -> Result<Vec<Submodule>, ReadError> {
        submodule::submodules(&self.local(), &|| self.terminal())
    }

    fn submodule_log(
        &self,
        path: &str,
        from: &CommitId,
        to: &CommitId,
    ) -> Result<Option<SubmoduleLog>, ReadError> {
        submodule::log(&self.local(), path, from, to)
    }

    fn reflog(&self, name: &str) -> Result<Option<Vec<ReflogEntry>>, ReadError> {
        reflog::reflog(&self.local(), name)
    }

    fn reflog_names(&self) -> Result<Vec<String>, ReadError> {
        reflog::reflog_names(&self.local())
    }

    fn tracked_files(&self) -> Result<Vec<String>, ReadError> {
        files::tracked(&self.local())
    }

    fn tracking(&self) -> Result<Vec<Tracking>, ReadError> {
        tracking::tracking(&self.reopened()?)
    }

    fn remotes(&self) -> Result<Vec<Remote>, ReadError> {
        Ok(tracking::remotes(&self.reopened()?))
    }

    fn git_flow(&self) -> Option<GitFlow> {
        gitflow::settings(&self.reopened().ok()?)
    }

    fn conflict(&self, path: &str) -> Result<ConflictFile, ReadError> {
        conflict::conflict(&self.local(), path)
    }

    fn conflicts(&self) -> Result<Conflicts, ReadError> {
        conflict::conflicts(&self.local())
    }

    fn operation(&self) -> Result<Option<Operation>, ReadError> {
        Ok(operation::operation(&self.local()))
    }

    fn history(&self) -> Result<History, ReadError> {
        self.history_in_two_times(None, &mut |_| {})
    }

    fn history_knowing(&self, known: &History) -> Result<History, ReadError> {
        self.history_in_two_times(Some(known), &mut |_| {})
    }

    fn history_in_two_times(
        &self,
        known: Option<&History>,
        first: &mut dyn FnMut(History),
    ) -> Result<History, ReadError> {
        walk::history(&self.local(), known, self.first_part, first)
    }

    fn texts(&self) -> Arc<dyn CommitTexts> {
        Arc::new(walk::Texts(self.repo.clone()))
    }

    fn is_shallow(&self) -> bool {
        self.local().is_shallow().unwrap_or_default()
    }

    fn sparse_tree(&self) -> Result<Option<SparseTree>, ReadError> {
        sparse::sparse_tree(&self.reopened()?)
    }

    fn all_paths(&self) -> Result<Vec<String>, ReadError> {
        sparse::all_paths(&self.local())
    }

    fn find_in_messages(
        &self,
        ids: &[CommitId],
        lowercase: &str,
        cancelled: &AtomicBool,
    ) -> Result<Vec<CommitId>, ReadError> {
        search::find_in_messages(&self.local(), ids, lowercase, cancelled)
    }

    fn commit_details(&self, id: &CommitId) -> Result<CommitDetails, ReadError> {
        diff::commit_details(&self.local(), id)
    }

    fn file_diff(&self, id: &CommitId, path: &str) -> Result<FileDiff, ReadError> {
        diff::file_diff(&self.local(), id, path)
    }

    fn compare(&self, base: &CommitId, target: &CommitId) -> Result<Vec<FileChange>, ReadError> {
        diff::compare(&self.local(), base, target)
    }

    fn compare_file_diff(
        &self,
        base: &CommitId,
        target: &CommitId,
        path: &str,
    ) -> Result<FileDiff, ReadError> {
        diff::compare_file_diff(&self.local(), base, target, path)
    }

    fn compare_with_now(
        &self,
        from: &CommitId,
        backwards: bool,
    ) -> Result<Vec<FileChange>, ReadError> {
        now::changes(self.local(), &|| self.terminal(), from, backwards)
    }

    fn compare_with_now_file_diff(
        &self,
        from: &CommitId,
        backwards: bool,
        path: &str,
    ) -> Result<FileDiff, ReadError> {
        now::file_diff(self.local(), &|| self.terminal(), from, backwards, path)
    }

    fn file_history(&self, from: &CommitId, path: &str) -> Result<Vec<FileRevision>, ReadError> {
        history::file_history(&self.local(), from, path)
    }

    fn blame(&self, id: &CommitId, path: &str) -> Result<FileBlame, ReadError> {
        blame::blame(&self.local(), id, path)
    }

    fn commit_folder(&self, id: &CommitId, folder: &str) -> Result<Vec<TreeEntry>, ReadError> {
        commit_files::folder(&self.local(), id, folder)
    }

    fn commit_files(&self, id: &CommitId) -> Result<Vec<String>, ReadError> {
        commit_files::all(&self.local(), id)
    }

    fn file_content(&self, id: &CommitId, path: &str) -> Result<FileContent, ReadError> {
        commit_files::content(&self.local(), id, path)
    }

    fn hooks(&self) -> HookSet {
        self.reopened()
            .map_or_else(|_| HookSet::default(), |repo| hooks::all(&repo))
    }

    fn active_hooks(&self) -> Vec<String> {
        self.reopened()
            .map_or_else(|_| Vec::new(), |repo| hooks::active(&repo))
    }

    fn message_template(&self) -> MessageTemplate {
        self.reopened().map_or_else(
            |_| MessageTemplate::default(),
            |repo| message_template::read(&repo),
        )
    }

    fn rebase_plan(&self, base: &CommitId) -> Result<RebasePlan, ReadError> {
        rebase::plan(&self.local(), base)
    }

    fn get_ready(&self) {
        // The terminal answers here, if a filter of the user needs its search path.
        let _ = working::make_safe(&mut self.local(), &|| self.terminal());
    }

    fn working_changes(&self) -> Result<WorkingChanges, ReadError> {
        working::changes(self.local(), &|| self.terminal())
    }

    fn working_file_diff(&self, area: ChangeArea, path: &str) -> Result<FileDiff, ReadError> {
        working::file_diff(self.local(), &|| self.terminal(), area, path)
    }

    fn file_versions(&self, source: &DiffSource, path: &str) -> Result<FileVersions, ReadError> {
        versions::read(self.local(), &|| self.terminal(), source, path)
    }

    fn partial_patch(
        &self,
        area: ChangeArea,
        path: &str,
        selected: &[DiffLine],
    ) -> Result<Option<Vec<u8>>, ReadError> {
        working::partial_patch(self.local(), &|| self.terminal(), area, path, selected)
    }

    fn without_lines(
        &self,
        path: &str,
        selected: &[DiffLine],
    ) -> Result<Option<WithoutLines>, ReadError> {
        working::without_lines(self.local(), &|| self.terminal(), path, selected)
    }

    fn revert_lines(
        &self,
        id: &CommitId,
        path: &str,
        selected: &[DiffLine],
    ) -> Result<RevertedLines, ReadError> {
        revert_lines::revert_lines(self.local(), &|| self.terminal(), id, path, selected)
    }
}
