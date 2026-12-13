//! The folders of files a repository has: the main one and the ones `git worktree` adds.

use std::path::PathBuf;

use crate::commit::CommitId;

/// What a worktree has checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeHead {
    Branch(String),
    Detached(CommitId),
    /// A branch with no commit yet.
    Unborn(String),
}

/// A folder of files sharing the repository with the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: WorktreeHead,
    /// The folder the repository was made in; it cannot be removed.
    pub main: bool,
    /// Why it is locked, empty when no reason was given; `None` when it is not locked.
    pub lock: Option<String>,
    /// Its folder does not exist any more.
    pub missing: bool,
}

impl Worktree {
    /// The branch it has checked out, if any.
    pub fn branch(&self) -> Option<&str> {
        match &self.head {
            WorktreeHead::Branch(name) | WorktreeHead::Unborn(name) => Some(name),
            WorktreeHead::Detached(_) => None,
        }
    }

    /// Name of its folder.
    pub fn folder_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worktree(head: WorktreeHead) -> Worktree {
        Worktree {
            path: PathBuf::from("/work/fluxio-fix-login"),
            head,
            main: false,
            lock: None,
            missing: false,
        }
    }

    #[test]
    fn branch_of_a_worktree_on_a_branch() {
        let on_branch = worktree(WorktreeHead::Branch("fix/login".into()));
        assert_eq!(on_branch.branch(), Some("fix/login"));
        let unborn = worktree(WorktreeHead::Unborn("main".into()));
        assert_eq!(unborn.branch(), Some("main"));
    }

    #[test]
    fn no_branch_when_detached() {
        let detached = worktree(WorktreeHead::Detached(CommitId::new("a".repeat(40))));
        assert_eq!(detached.branch(), None);
    }

    #[test]
    fn folder_name_is_the_last_part_of_the_path() {
        let detached = worktree(WorktreeHead::Branch("x".into()));
        assert_eq!(detached.folder_name(), "fluxio-fix-login");
    }
}
