//! Watching a work tree folder by folder, where one watch does not cover a whole tree.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use notify_debouncer_mini::notify::{ErrorKind, RecursiveMode, Watcher};

use crate::ignored::Ignored;

/// How long folders are added in one go: what changes in the meantime waits.
const SLICE: Duration = Duration::from_millis(50);

/// The folders watched in a work tree, and those waiting for it.
pub struct WatchedFolders {
    top: PathBuf,
    limit: usize,
    watched: HashSet<PathBuf>,
    waiting: VecDeque<PathBuf>,
}

impl WatchedFolders {
    /// No folder yet, and never more than `limit`.
    pub fn new(top: PathBuf, limit: usize) -> Self {
        Self {
            top,
            limit,
            watched: HashSet::new(),
            waiting: VecDeque::new(),
        }
    }

    /// Whether folders are still to be watched.
    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Will watch a folder and those below.
    pub fn add(&mut self, folder: PathBuf) {
        self.waiting.push_back(folder);
    }

    /// Will watch the folders made, moved or no longer ignored among what changed.
    pub fn add_changed(&mut self, changed: &[&Path], watcher: &mut dyn Watcher) {
        let before = self.waiting.len();
        for path in changed {
            if is_folder(path) {
                self.add(path.to_path_buf());
            } else if path.file_name() == Some(OsStr::new(".gitignore")) {
                self.waiting.extend(path.parent().map(Path::to_path_buf));
            }
        }
        if self.waiting.len() > before {
            self.release_missing(watcher);
        }
    }

    /// A folder that moved keeps its watch under its old name: it is given back first.
    fn release_missing(&mut self, watcher: &mut dyn Watcher) {
        self.watched.retain(|folder| {
            let is_here = is_folder(folder);
            if !is_here {
                let _ = watcher.unwatch(folder);
            }
            is_here
        });
    }

    /// Watches the folders waiting, nearest first, for a short while.
    pub fn watch_waiting(&mut self, ignored: &mut Ignored, watcher: &mut dyn Watcher) {
        let end = Instant::now() + SLICE;
        while Instant::now() < end
            && let Some(folder) = self.waiting.pop_front()
        {
            let place = folder.strip_prefix(&self.top).unwrap_or(&folder);
            if ignored.has_all_of(place) {
                continue;
            }
            if self.watched.len() >= self.limit && !self.watched.contains(&folder) {
                return self.waiting.clear();
            }
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    // Listed once watched: a folder made in between is reported.
                    self.waiting.extend(folders_in(&folder));
                    self.watched.insert(folder);
                }
                // The system has none left.
                Err(err) if matches!(err.kind, ErrorKind::MaxFilesWatch) => self.waiting.clear(),
                Err(_) => {}
            }
        }
    }
}

/// Whether a path is a folder, and not a link to one.
pub fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|data| data.is_dir())
}

/// The folders in a folder, without the one git keeps for itself.
fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| entry.file_name() != ".git")
        .map(|entry| entry.path())
        .collect()
}

#[cfg(test)]
mod tests {
    use fluxio_testkit::git;
    use notify_debouncer_mini::notify::NullWatcher;

    use super::*;

    /// A repository with these folders, and what is ignored.
    fn repo_with(folders: &[&str], ignored: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q"]);
        std::fs::write(dir.path().join(".gitignore"), ignored).unwrap();
        for folder in folders {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        dir
    }

    /// Watches everything waiting; gives the folders watched, sorted, from the top.
    fn watch_all(folders: &mut WatchedFolders) -> Vec<String> {
        let repo = gix::open(&folders.top).unwrap();
        while folders.is_waiting() {
            folders.watch_waiting(&mut Ignored::read(&repo), &mut NullWatcher);
        }
        let watched = folders.watched.iter();
        let names = watched.map(|folder| folder.strip_prefix(&folders.top).unwrap());
        let mut names: Vec<String> = names
            .map(|name| name.display().to_string().replace('\\', "/"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn what_git_overlooks_is_not_watched() {
        let dir = repo_with(&["src/ui", "target/debug", "docs"], "target/\n");
        let mut folders = WatchedFolders::new(dir.path().to_path_buf(), 100);
        folders.add(dir.path().to_path_buf());
        assert_eq!(watch_all(&mut folders), ["", "docs", "src", "src/ui"]);
    }

    #[test]
    fn the_nearest_folders_come_first_when_there_are_too_many() {
        let dir = repo_with(&["a/deep/er", "b/deep/er", "c"], "");
        let mut folders = WatchedFolders::new(dir.path().to_path_buf(), 4);
        folders.add(dir.path().to_path_buf());
        assert_eq!(watch_all(&mut folders), ["", "a", "b", "c"]);
        assert!(!folders.is_waiting());
    }

    #[test]
    fn a_folder_that_left_gives_its_place() {
        let dir = repo_with(&["a", "b"], "");
        let top = dir.path();
        let mut folders = WatchedFolders::new(top.to_path_buf(), 3);
        folders.add(top.to_path_buf());
        assert_eq!(watch_all(&mut folders), ["", "a", "b"]);
        std::fs::rename(top.join("a"), top.join("c")).unwrap();
        folders.add_changed(&[&top.join("a"), &top.join("c")], &mut NullWatcher);
        assert_eq!(watch_all(&mut folders), ["", "b", "c"]);
    }
}
