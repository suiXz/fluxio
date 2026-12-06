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

/// Calls back when HEAD or a ref changes; stops watching when dropped.
pub struct RepositoryWatcher {
    _debouncer: Debouncer<RecommendedWatcher>,
}

impl RepositoryWatcher {
    pub fn start(
        repo: &GixRepository,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<Self, WatchError> {
        let git_dir = canonical(repo.git_dir());
        let common_dir = canonical(repo.common_dir());
        let filter = RefPaths {
            head: git_dir.join("HEAD"),
            packed_refs: common_dir.join("packed-refs"),
            refs: common_dir.join("refs"),
        };
        let watched_refs = filter.refs.clone();

        let mut debouncer = new_debouncer(DEBOUNCE, move |result: DebounceEventResult| {
            match result {
                Ok(DebouncedEventBatch::Events(events)) => {
                    if events.iter().any(|e| filter.matches(&e.path)) {
                        on_change();
                    }
                }
                // Events were missed: assume the repository changed.
                Ok(_) => on_change(),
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
        Ok(Self {
            _debouncer: debouncer,
        })
    }
}

struct RefPaths {
    head: PathBuf,
    packed_refs: PathBuf,
    refs: PathBuf,
}

impl RefPaths {
    fn matches(&self, path: &Path) -> bool {
        if path.extension().is_some_and(|ext| ext == "lock") {
            return false;
        }
        path == self.head || path == self.packed_refs || path.starts_with(&self.refs)
    }
}

fn canonical(path: PathBuf) -> PathBuf {
    path.canonicalize().unwrap_or(path)
}
