//! What each system does its own way: the rest of the crate asks here, and never looks at the system.

use std::path::{Path, PathBuf};

#[cfg(unix)]
#[path = "unix.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use system::{
    GIT, GIT_LFS, SystemWatcher, ask_group_to_end, caller, git_places, is_executable, kill_group,
    lead_group, link_support, make_link, make_private_folder, may_run, set_executable,
    terminal_env, watch_limit, with_search_path, without_window,
};

/// The full path, without links. Windows would also write it `\\?\C:\…`, which git refuses.
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(path)
}

/// A path that git wrote, with the separators of this system: git uses `/` on Windows too.
pub fn native(path: &Path) -> PathBuf {
    path.components().collect()
}
