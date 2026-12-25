use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use notify_debouncer_mini::notify::{self, RecursiveMode};
use notify_debouncer_mini::{
    Config, DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer_opt,
};

use crate::ignored::Ignored;
use crate::watched_folders::{WatchedFolders, is_folder};
use crate::{GixRepository, host};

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
    news: Sender<News>,
}

/// What the thread of a watcher is told.
enum News {
    Changed(Vec<PathBuf>),
    /// Events were lost: anything may have changed.
    Missed,
    Stop,
}

impl RepositoryWatcher {
    pub fn start(
        repo: &GixRepository,
        on_change: impl Fn(RepoChange) + Send + 'static,
    ) -> Result<Self, WatchError> {
        let paths = Paths::of(repo);
        let (news, received) = mpsc::channel();
        let events = news.clone();
        let config = Config::default().with_timeout(DEBOUNCE);
        let mut debouncer = new_debouncer_opt(config, move |result: DebounceEventResult| {
            let _ = match result {
                Ok(DebouncedEventBatch::Events(batch)) => {
                    let changed = batch.into_iter().map(|event| event.path).collect();
                    events.send(News::Changed(changed))
                }
                Ok(_) => events.send(News::Missed),
                Err(_) => Ok(()),
            };
        })?;
        let watcher = debouncer.watcher();
        watcher.watch(&paths.git_dir, RecursiveMode::NonRecursive)?;
        if paths.common_dir != paths.git_dir {
            watcher.watch(&paths.common_dir, RecursiveMode::NonRecursive)?;
        }
        if paths.refs.is_dir() {
            watcher.watch(&paths.refs, RecursiveMode::Recursive)?;
        }
        let folders = match (&paths.work_tree, host::watch_limit()) {
            (Some(top), Some(limit)) => Some(WatchedFolders::new(top.clone(), limit)),
            (Some(top), None) => {
                watcher.watch(top, RecursiveMode::Recursive)?;
                None
            }
            (None, _) => None,
        };
        let watching = Watching {
            repo: repo.repo.clone(),
            paths,
            debouncer,
            folders,
        };
        std::thread::Builder::new()
            .name("repository watcher".into())
            .spawn(move || watching.run(&received, on_change))
            .map_err(notify::Error::io)?;
        Ok(Self { news })
    }
}

impl Drop for RepositoryWatcher {
    fn drop(&mut self) {
        let _ = self.news.send(News::Stop);
    }
}

/// What the thread of a watcher works with.
struct Watching {
    repo: gix::ThreadSafeRepository,
    paths: Paths,
    debouncer: Debouncer<host::SystemWatcher>,
    /// Where one watch does not cover the whole work tree.
    folders: Option<WatchedFolders>,
}

impl Watching {
    fn run(mut self, news: &Receiver<News>, on_change: impl Fn(RepoChange)) {
        self.watch_everything();
        loop {
            // Folders are added while nothing happens.
            let patience = match self.is_waiting() {
                true => Duration::ZERO,
                false => Duration::MAX,
            };
            let change = match news.recv_timeout(patience) {
                Ok(News::Changed(changed)) => self.follow(&changed),
                Ok(News::Missed) => {
                    self.watch_everything();
                    Some(RepoChange::History)
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.watch_folders();
                    None
                }
                Ok(News::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            };
            if let Some(change) = change {
                on_change(change);
            }
        }
    }

    /// Whether folders are still to be watched.
    fn is_waiting(&self) -> bool {
        let folders = self.folders.as_ref();
        folders.is_some_and(WatchedFolders::is_waiting)
    }

    /// Starts again from the top of the work tree.
    fn watch_everything(&mut self) {
        if let (Some(folders), Some(root)) = (&mut self.folders, &self.paths.work_tree) {
            folders.add(root.clone());
        }
    }

    /// Watches some of the folders waiting for it.
    fn watch_folders(&mut self) {
        if let Some(folders) = &mut self.folders {
            let repo = self.repo.to_thread_local();
            folders.watch_waiting(&mut Ignored::read(&repo), self.debouncer.watcher());
        }
    }

    /// Says what changed, once the new folders are watched.
    fn follow(&mut self, changed: &[PathBuf]) -> Option<RepoChange> {
        let paths = changed.iter().map(PathBuf::as_path);
        let (in_git, files): (Vec<&Path>, Vec<&Path>) =
            paths.partition(|path| self.paths.is_git(path));
        let in_git = in_git
            .iter()
            .filter_map(|path| self.paths.git_change(path))
            .max();
        if let Some(folders) = &mut self.folders {
            folders.add_changed(&files, self.debouncer.watcher());
        }
        if self.is_waiting() {
            self.watch_folders();
        }
        in_git.max(self.any_counts(&files).then_some(RepoChange::Files))
    }

    /// Whether git looks at one of these files.
    fn any_counts(&self, files: &[&Path]) -> bool {
        let Some(top) = self.paths.work_tree.as_ref().filter(|_| !files.is_empty()) else {
            return false;
        };
        let repo = self.repo.to_thread_local();
        let mut ignored = Ignored::read(&repo);
        let mut places = files
            .iter()
            .map(|path| (path, path.strip_prefix(top).unwrap_or(path)));
        places.any(|(path, place)| !ignored.has(place, is_folder(path)))
    }
}

/// Where a repository keeps what is watched.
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
    fn of(repo: &GixRepository) -> Self {
        let git_dir = canonical(repo.git_dir());
        let common_dir = canonical(repo.common_dir());
        Self {
            head: git_dir.join("HEAD"),
            index: git_dir.join("index"),
            config: common_dir.join("config"),
            packed_refs: common_dir.join("packed-refs"),
            refs: common_dir.join("refs"),
            work_tree: repo.work_tree().map(canonical),
            git_dir,
            common_dir,
        }
    }

    /// Whether a path is in the folders of git, rather than in the work tree.
    fn is_git(&self, path: &Path) -> bool {
        path.starts_with(&self.git_dir) || path.starts_with(&self.common_dir)
    }

    /// What a change in the folders of git means.
    fn git_change(&self, path: &Path) -> Option<RepoChange> {
        if path.extension().is_some_and(|ext| ext == "lock") {
            return None;
        }
        let is_operation = OPERATIONS
            .iter()
            .any(|name| path == self.git_dir.join(name));
        let is_history = path == self.head
            || path == self.config
            || path == self.packed_refs
            || path.starts_with(&self.refs)
            || is_operation;
        match is_history {
            true => Some(RepoChange::History),
            false => (path == self.index).then_some(RepoChange::Files),
        }
    }
}

fn canonical(path: PathBuf) -> PathBuf {
    host::canonical(&path).unwrap_or(path)
}
