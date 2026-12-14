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

/// The submodules left behind by a new expected commit: the parent moved, they did not.
pub fn newly_outdated<'a>(before: &[Submodule], after: &'a [Submodule]) -> Vec<&'a Submodule> {
    let moved = |sub: &Submodule| {
        let old = before.iter().find(|old| old.path == sub.path);
        old.is_none_or(|old| old.expected != sub.expected)
    };
    after
        .iter()
        .filter(|sub| sub.state() == SubmoduleState::OtherCommit && moved(sub))
        .collect()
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
    fn outdated_only_when_the_expected_commit_moved() {
        let before = vec![up_to_date()];
        let mut moved = up_to_date();
        moved.expected = id('b');
        let after = vec![moved.clone()];
        assert_eq!(newly_outdated(&before, &after), vec![&moved]);
        // Already behind before: it was announced then, or the user chose it.
        assert!(newly_outdated(&after, &after).is_empty());
    }

    #[test]
    fn a_commit_moved_inside_the_submodule_is_not_outdated() {
        let before = vec![up_to_date()];
        let mut checked_out = up_to_date();
        checked_out.current = id('c');
        assert!(newly_outdated(&before, &[checked_out]).is_empty());
    }

    #[test]
    fn a_new_submodule_on_another_commit_is_outdated() {
        let mut new = up_to_date();
        new.current = id('c');
        let after = vec![new.clone()];
        assert_eq!(newly_outdated(&[], &after), vec![&new]);
        let mut not_cloned = up_to_date();
        not_cloned.initialized = false;
        not_cloned.current = None;
        assert!(newly_outdated(&[], &[not_cloned]).is_empty());
    }

    #[test]
    fn folder_name_is_the_last_part_of_the_path() {
        assert_eq!(up_to_date().folder_name(), "parser");
        let mut top = up_to_date();
        top.path = "theme".into();
        assert_eq!(top.folder_name(), "theme");
    }
}
