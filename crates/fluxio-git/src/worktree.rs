//! The worktrees of a repository, read from its shared git directory.

use std::path::{Path, PathBuf};

use fluxio_core::{Head, ReadError, Worktree, WorktreeHead};

use crate::convert::{backend, text};
use crate::refs::head;

/// The main worktree first, when the repository has one, then the linked ones by path.
pub fn worktrees(repo: &gix::Repository) -> Result<Vec<Worktree>, ReadError> {
    let mut list = Vec::new();
    let main = repo.main_repo().map_err(backend)?;
    if let Some(path) = main.workdir() {
        list.push(Worktree {
            path: absolute(path),
            head: head_of(&main)?,
            main: true,
            lock: None,
            missing: !path.exists(),
        });
    }
    let mut linked = Vec::new();
    for proxy in repo.worktrees().map_err(backend)? {
        let Ok(path) = proxy.base() else {
            continue;
        };
        let lock = proxy.lock_reason().map(|reason| text(&reason));
        let opened = proxy.into_repo_with_possibly_inaccessible_worktree();
        let head = opened.map_err(backend).and_then(|repo| head_of(&repo))?;
        linked.push(Worktree {
            missing: !path.exists(),
            path: absolute(&path),
            head,
            main: false,
            lock,
        });
    }
    linked.sort_by(|a, b| a.path.cmp(&b.path));
    list.extend(linked);
    Ok(list)
}

fn head_of(repo: &gix::Repository) -> Result<WorktreeHead, ReadError> {
    Ok(match head(repo)? {
        Head::Branch { name, .. } => WorktreeHead::Branch(name),
        Head::Detached { target } => WorktreeHead::Detached(target),
        Head::Unborn { name } => WorktreeHead::Unborn(name),
    })
}

/// The path without `..` nor links when it exists, so that it can be compared with others.
fn absolute(path: &Path) -> PathBuf {
    crate::host::canonical(path).unwrap_or_else(|_| crate::host::native(path))
}
