//! The repositories a repository holds in some of its folders, as `git submodule` records them.

use crate::commit::{Commit, CommitId};

/// What a submodule needs, most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmoduleState {
    /// In conflict: a merge or a rebase brought two commits for it.
    Conflict,
    /// Its folder was deleted by hand.
    Missing,
    /// Declared, never cloned here.
    NotInitialized,
    /// On another commit than the one the repository expects.
    OtherCommit,
    /// Its files have changes of their own.
    Modified,
    UpToDate,
}

/// A repository held in a folder of this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submodule {
    pub name: String,
    /// Folder in the repository, with `/` between its parts.
    pub path: String,
    pub url: String,
    /// Branch it follows, as `.gitmodules` says.
    pub branch: Option<String>,
    /// Commit the repository records for it, in its index.
    pub expected: Option<CommitId>,
    /// Commit checked out in its folder.
    pub current: Option<CommitId>,
    pub initialized: bool,
    pub missing: bool,
    /// Changed or new files inside it.
    pub modified: bool,
    pub conflict: bool,
    /// Commits of `current` not in `expected`, then of `expected` not in `current`, when both are known.
    pub relation: Option<(usize, usize)>,
}

impl Submodule {
    pub fn state(&self) -> SubmoduleState {
        if self.conflict {
            SubmoduleState::Conflict
        } else if self.missing {
            SubmoduleState::Missing
        } else if !self.initialized {
            SubmoduleState::NotInitialized
        } else if self.current != self.expected {
            SubmoduleState::OtherCommit
        } else if self.modified {
            SubmoduleState::Modified
        } else {
            SubmoduleState::UpToDate
        }
    }

    /// Name of its folder.
    pub fn folder_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// The commits between two commits of a submodule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubmoduleLog {
    /// In the new commit and not the old one, newest first.
    pub ahead: Vec<Commit>,
    /// In the old commit and not the new one, newest first.
    pub behind: Vec<Commit>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(c: char) -> Option<CommitId> {
        Some(CommitId::new(c.to_string().repeat(40)))
    }

    fn up_to_date() -> Submodule {
        Submodule {
            name: "libs/parser".into(),
            path: "libs/parser".into(),
            url: "https://example.test/parser.git".into(),
            branch: None,
            expected: id('a'),
            current: id('a'),
            initialized: true,
            missing: false,
            modified: false,
            conflict: false,
            relation: Some((0, 0)),
        }
    }

    #[test]
    fn same_commit_and_no_change_is_up_to_date() {
        assert_eq!(up_to_date().state(), SubmoduleState::UpToDate);
    }

    #[test]
    fn another_commit_comes_before_changed_files() {
        let mut sub = up_to_date();
        sub.modified = true;
        assert_eq!(sub.state(), SubmoduleState::Modified);
        sub.current = id('b');
        assert_eq!(sub.state(), SubmoduleState::OtherCommit);
    }

    #[test]
    fn not_cloned_missing_and_conflict_come_first() {
        let mut sub = up_to_date();
        sub.initialized = false;
        sub.current = None;
        assert_eq!(sub.state(), SubmoduleState::NotInitialized);
        sub.missing = true;
        assert_eq!(sub.state(), SubmoduleState::Missing);
        sub.conflict = true;
        assert_eq!(sub.state(), SubmoduleState::Conflict);
    }

    #[test]
    fn folder_name_is_the_last_part_of_the_path() {
        assert_eq!(up_to_date().folder_name(), "parser");
        let mut top = up_to_date();
        top.path = "theme".into();
        assert_eq!(top.folder_name(), "theme");
    }
}
