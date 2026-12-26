//! Says, without touching anything, what a merge of two branches would leave to resolve.

use fluxio_core::CommitId;

use crate::actions::Git;
use crate::patch::Scratch;

impl Git {
    /// The files that would be in conflict if `from` were merged into `into`; `None` when git
    /// cannot tell, as before its version 2.38.
    pub fn foresee_merge(&self, into: &CommitId, from: &CommitId) -> Option<Vec<String>> {
        // What the merge makes goes in a folder of its own, not in the repository.
        let scratch = Scratch::new().ok()?;
        let objects = self.read(&["rev-parse", "--git-path", "objects"])?;
        let objects = std::path::absolute(self.root.join(objects)).ok()?;
        let output = self
            .command()
            .env("GIT_OBJECT_DIRECTORY", scratch.folder("objects").ok()?)
            .env(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                std::env::join_paths([objects]).ok()?,
            )
            .args(["merge-tree", "--write-tree", "--name-only"])
            .args(["--no-messages", "-z", into.as_str(), from.as_str()])
            .output()
            .ok()?;
        match output.status.code()? {
            0 => Some(Vec::new()),
            // Without the tree it made, git has stopped before the merge.
            1 if !output.stdout.is_empty() => {
                let said = String::from_utf8_lossy(&output.stdout);
                let files = said.split('\0').skip(1).filter(|file| !file.is_empty());
                Some(files.map(str::to_owned).collect())
            }
            _ => None,
        }
    }
}
