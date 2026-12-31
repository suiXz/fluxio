//! Says, without touching anything, what a merge of two branches would leave to resolve.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;

use fluxio_core::CommitId;

use crate::actions::Git;
use crate::patch::Scratch;

/// Where what is only tried out is written: a folder of its own, not the repository.
pub(crate) struct Apart {
    _scratch: Scratch,
    made: PathBuf,
    /// The objects of the repository, which git reads from there.
    read: OsString,
}

impl Apart {
    pub(crate) fn new(git: &Git) -> Option<Self> {
        let scratch = Scratch::new().ok()?;
        let objects = git.read(&["rev-parse", "--git-path", "objects"])?;
        let objects = std::path::absolute(git.root.join(objects)).ok()?;
        Some(Self {
            made: scratch.folder("objects").ok()?,
            read: std::env::join_paths([objects]).ok()?,
            _scratch: scratch,
        })
    }
}

/// The files that `git merge-tree --name-only -z` names after the tree it made.
pub(crate) fn files_in_conflict(said: &[u8]) -> Vec<String> {
    let said = String::from_utf8_lossy(said);
    let files = said.split('\0').skip(1).filter(|file| !file.is_empty());
    files.map(str::to_owned).collect()
}

impl Git {
    pub(crate) fn command_in(&self, apart: &Apart) -> Command {
        let mut command = self.command();
        command
            .env("GIT_OBJECT_DIRECTORY", &apart.made)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &apart.read);
        command
    }

    /// The files that would be in conflict if `from` were merged into `into`; `None` when git
    /// cannot tell, as before its version 2.38.
    pub fn foresee_merge(&self, into: &CommitId, from: &CommitId) -> Option<Vec<String>> {
        let apart = Apart::new(self)?;
        let output = self
            .command_in(&apart)
            .args(["merge-tree", "--write-tree", "--name-only"])
            .args(["--no-messages", "-z", into.as_str(), from.as_str()])
            .output()
            .ok()?;
        match output.status.code()? {
            0 => Some(Vec::new()),
            // Without the tree it made, git has stopped before the merge.
            1 if !output.stdout.is_empty() => Some(files_in_conflict(&output.stdout)),
            _ => None,
        }
    }
}
