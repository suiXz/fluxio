//! What git overlooks in a work tree.

use std::path::Path;

use gix::bstr::BStr;
use gix::index::State;
use gix::index::entry::Mode;
use gix::path::{into_bstr, to_unix_separators_on_windows};
use gix::worktree::stack::state::ignore::Source;

/// The rules of the `.gitignore` files, and the files tracked in spite of them.
pub struct Ignored<'repo> {
    /// `None` when they cannot be read: nothing is ignored then.
    rules: Option<(gix::worktree::Index, gix::AttributeStack<'repo>)>,
}

impl<'repo> Ignored<'repo> {
    /// The rules as they are now.
    pub fn read(repo: &'repo gix::Repository) -> Self {
        let index = repo.index_or_empty().ok();
        let rules = index.and_then(|index| {
            let source = Source::WorktreeThenIdMappingIfNotSkipped;
            let stack = repo.excludes(&index, None, source).ok()?;
            Some((index, stack))
        });
        Self { rules }
    }

    /// Whether git overlooks a file or a folder, given from the top of the work tree.
    pub fn has(&mut self, path: &Path, is_folder: bool) -> bool {
        self.matches(path, is_folder, |index, path| {
            index.entry_by_path(path).is_some()
        })
    }

    /// Whether git overlooks a folder and everything in it.
    pub fn has_all_of(&mut self, folder: &Path) -> bool {
        self.matches(folder, true, State::path_is_directory)
    }

    fn matches(
        &mut self,
        path: &Path,
        is_folder: bool,
        is_tracked: impl Fn(&State, &BStr) -> bool,
    ) -> bool {
        let (Some((index, stack)), Ok(name)) = (&mut self.rules, into_bstr(path)) else {
            return false;
        };
        // The top of the work tree is never ignored.
        if name.is_empty() {
            return false;
        }
        let mode = if is_folder { Mode::DIR } else { Mode::FILE };
        let place = stack.at_path(path, Some(mode));
        let is_ignored = place.is_ok_and(|place| place.is_excluded());
        is_ignored && !is_tracked(index, &to_unix_separators_on_windows(name))
    }
}
