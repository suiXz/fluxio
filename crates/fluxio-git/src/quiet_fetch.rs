//! The fetch that Fluxio makes by itself: it opens nothing, and leaves no trace but the new commits.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use crate::actions::{Git, GitAction, GitFailure};
use crate::process::{self, Stop};

impl Git {
    /// Fetches from every remote, and tells whether a branch or a tag has changed. Stopped, git is
    /// asked to end: it takes its lock files away.
    ///
    /// `leaves_fetch_head` is for a git that knows the option: `FETCH_HEAD` then stays as the last
    /// fetch of the user wrote it.
    pub fn fetch_quietly(
        &self,
        leaves_fetch_head: bool,
        cancelled: &AtomicBool,
    ) -> Result<bool, GitFailure> {
        let mut git = self.clone();
        git.env.quiet = true;
        git.told(&GitAction::Fetch { remote: None }, |git| {
            let mut command = git.pruning_command();
            command.args(["fetch", "--all", "--no-recurse-submodules"]);
            command.args(leaves_fetch_head.then_some("--no-write-fetch-head"));
            let stop = Stop::Ask;
            let said = git.noting_gone(|| {
                process::run_whole(&mut command, &git.env, None, cancelled, true, stop, |_| {})
            })?;
            // Whatever its language, git writes "what it was -> where it is" for each change.
            Ok(said.iter().any(|text| text.contains(" -> ")))
        })
    }
}

/// When git last fetched something in the repository at `root`.
pub fn last_fetch(root: &Path) -> Option<SystemTime> {
    let file = gix::open(root).ok()?.git_dir().join("FETCH_HEAD");
    // A fetch that fails leaves it empty.
    let about = file.metadata().ok().filter(|about| about.len() > 0)?;
    about.modified().ok()
}
