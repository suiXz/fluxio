//! Adds, updates and removes submodules, once what git would not check is.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::{Git, GitAction, GitFailure, GitProblem};

/// Work in a submodule that only its folder holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SubmoduleWork {
    /// Changed, staged or new files.
    pub files: usize,
    /// Commits of its HEAD that no remote branch has.
    pub unpushed: usize,
}

impl SubmoduleWork {
    pub fn is_empty(&self) -> bool {
        self.files == 0 && self.unpushed == 0
    }
}

impl Git {
    /// Runs a submodule action once Fluxio has checked what git would not.
    pub(super) fn submodule(
        &self,
        action: &GitAction,
        cancelled: &AtomicBool,
    ) -> Result<(), GitFailure> {
        let outside = |path: &str| GitFailure::from(GitProblem::OutsideRepository(path.to_owned()));
        let mut command = self.command();
        command.args(action.args());
        match action {
            GitAction::UpdateSubmodules { paths } => {
                if let Some(path) = paths.iter().find(|path| !is_inside(path)) {
                    return Err(outside(path));
                }
            }
            GitAction::AddSubmodule { url, path, .. } => {
                if url.trim().is_empty() {
                    return Err(GitProblem::EmptyUrl.into());
                }
                if !is_inside(path) {
                    return Err(outside(path));
                }
                let folder = self.root.join(path);
                let full =
                    std::fs::read_dir(&folder).map_or(folder.exists(), |mut f| f.next().is_some());
                if full {
                    return Err(GitProblem::FolderNotEmpty(folder).into());
                }
            }
            GitAction::RemoveSubmodule { path, force } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                let work = self.submodule_work(path);
                if !force && !work.is_empty() {
                    return Err(GitProblem::SubmoduleDirty(work).into());
                }
                self.launch(&mut command, None, cancelled)?;
                let remove = [
                    "--literal-pathspecs",
                    "rm",
                    "--quiet",
                    "--force",
                    "--",
                    path,
                ];
                return self.launch(self.command().args(remove), None, cancelled);
            }
            GitAction::ResolveSubmodule { path, commit } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                command.arg(format!("160000,{commit},{path}"));
            }
            GitAction::RestoreSubmodule { path } => {
                if !is_inside(path) {
                    return Err(outside(path));
                }
                self.launch(&mut command, None, cancelled)?;
                let gitmodules = ["checkout", "--", ".gitmodules"];
                self.launch(self.command().args(gitmodules), None, cancelled)?;
                let update = ["submodule", "update", "--init", "--", path];
                return self.launch(self.command().args(update), None, cancelled);
            }
            _ => {}
        }
        let mut result = self.launch(&mut command, None, cancelled);
        if let Err(failure) = &mut result {
            failure.files.clear();
        }
        result
    }

    /// What a removal of the submodule at `path` would lose; nothing when it is not cloned.
    pub fn submodule_work(&self, path: &str) -> SubmoduleWork {
        let folder = self.root.join(path);
        // An empty folder would let git find the repository above it.
        if !is_inside(path) || !folder.join(".git").exists() {
            return SubmoduleWork::default();
        }
        let inside = Git {
            root: folder,
            ..self.clone()
        };
        let files = inside.read(&["status", "--porcelain", "--ignore-submodules=none"]);
        let unpushed = inside.read(&["rev-list", "--count", "HEAD", "--not", "--remotes"]);
        SubmoduleWork {
            files: files.map_or(0, |said| said.lines().count()),
            unpushed: unpushed.and_then(|n| n.parse().ok()).unwrap_or(0),
        }
    }
}

/// Whether a path given from the top of the repository stays inside it.
fn is_inside(path: &str) -> bool {
    let path = Path::new(path);
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}
