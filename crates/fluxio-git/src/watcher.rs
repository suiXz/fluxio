use std::path::{Path, PathBuf};
use std::time::Duration;

use notify_debouncer_mini::notify::{self, RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};

use crate::GixRepository;

const DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    #[error(transparent)]
    Notify(#[from] notify::Error),
}

/// Files and folders git leaves while an operation waits for the user.
const OPERATIONS: [&str; 6] = [
    "MERGE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "sequencer",
];

/// What changed in a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepoChange {
    /// The index or a file of the work tree.
    Files,
    /// HEAD, a ref or the settings; the files may have changed too.
    History,
}

/// Calls back when the repository changes; stops watching when dropped.
pub struct RepositoryWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
}

impl RepositoryWatcher {
    pub fn start(
        repo: &GixRepository,
        on_change: impl Fn(RepoChange) + Send + 'static,
    ) -> Result<Self, WatchError> {
        let git_dir = canonical(repo.git_dir());
        let common_dir = canonical(repo.common_dir());
        let work_tree = repo.work_tree().map(canonical);
        let paths = Paths {
            head: git_dir.join("HEAD"),
            index: git_dir.join("index"),
            config: common_dir.join("config"),
            packed_refs: common_dir.join("packed-refs"),
            refs: common_dir.join("refs"),
            git_dir: git_dir.clone(),
            common_dir: common_dir.clone(),
            work_tree: work_tree.clone(),
        };
        let watched_refs = paths.refs.clone();

        let mut debouncer = new_debouncer(DEBOUNCE, move |result: DebounceEventResult| {
            match result {
                Ok(DebouncedEventBatch::Events(events)) => {
                    let changes = events.iter().filter_map(|e| paths.change(&e.path));
                    if let Some(change) = changes.max() {
                        on_change(change);
                    }
                }
                // Events were missed: assume the repository changed.
                Ok(_) => on_change(RepoChange::History),
                Err(_) => {}
            }
        })?;
        let watcher = debouncer.watcher();
        watcher.watch(&git_dir, RecursiveMode::NonRecursive)?;
        if common_dir != git_dir {
            watcher.watch(&common_dir, RecursiveMode::NonRecursive)?;
        }
        if watched_refs.is_dir() {
            watcher.watch(&watched_refs, RecursiveMode::Recursive)?;
        }
        // Linux needs one watch per folder, dependencies included: too many.
        if let Some(work_tree) = work_tree.filter(|_| cfg!(target_os = "macos")) {
            watcher.watch(&work_tree, RecursiveMode::Recursive)?;
        }
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

struct Paths {
    head: PathBuf,
    index: PathBuf,
    config: PathBuf,
    packed_refs: PathBuf,
    refs: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
    work_tree: Option<PathBuf>,
}

impl Paths {
    fn change(&self, path: &Path) -> Option<RepoChange> {
        if path.starts_with(&self.git_dir) || path.starts_with(&self.common_dir) {
            let is_lock = path.extension().is_some_and(|ext| ext == "lock");
            let is_operation = OPERATIONS
                .iter()
                .any(|name| path == self.git_dir.join(name));
            let is_history = path == self.head
                || path == self.config
                || path == self.packed_refs
                || path.starts_with(&self.refs)
                || is_operation;
            return match is_lock {
                false if is_history => Some(RepoChange::History),
                false if path == self.index => Some(RepoChange::Files),
                _ => None,
            };
        }
        let work_tree = self.work_tree.as_ref()?;
        path.starts_with(work_tree).then_some(RepoChange::Files)
    }
}

fn canonical(path: PathBuf) -> PathBuf {
    crate::host::canonical(&path).unwrap_or(path)
}
