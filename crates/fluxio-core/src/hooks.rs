//! The scripts that git runs at some moments: before a commit, after a checkout…

use std::path::PathBuf;

/// The hooks of a repository, as they are on disk and in the settings of git.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HookSet {
    /// Where git looks for them.
    pub folder: PathBuf,
    pub place: HookPlace,
    /// In the order of `HOOK_NAMES`, those of the settings of git last.
    pub hooks: Vec<Hook>,
    /// Names of the ones that only call Git LFS.
    pub of_lfs: Vec<String>,
}

/// Whose folder it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HookPlace {
    /// The one git makes in each repository: it stays on this computer.
    #[default]
    Own,
    /// A folder of the repository, given from its root.
    Shared(String),
    /// A folder set for all the repositories, or away from this one.
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// As git names it: `pre-commit`.
    pub name: String,
    pub file: PathBuf,
    pub is_on: bool,
    pub source: HookSource,
    /// Nothing when it is not a text.
    pub script: Option<String>,
}

/// What wrote a hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookSource {
    Script,
    /// A tool runs what its own file says.
    Tool {
        name: &'static str,
        /// The file to change instead, when it is there.
        file: Option<PathBuf>,
    },
    /// `.husky`: a script that git runs through the ones of Husky.
    Husky,
    /// The settings of git: `file` is the one that has it, and `name` its section.
    Settings {
        section: String,
        is_local: bool,
    },
}

impl Hook {
    pub fn can_be_changed(&self) -> bool {
        matches!(self.source, HookSource::Script | HookSource::Husky) && self.script.is_some()
    }

    /// Whether git can leave out this one alone.
    pub fn can_be_cut(&self) -> bool {
        matches!(
            self.source,
            HookSource::Script | HookSource::Settings { .. }
        )
    }
}

/// The hooks that run on the computer of the user, the usual ones first.
pub const HOOK_NAMES: [&str; 14] = [
    "pre-commit",
    "commit-msg",
    "pre-push",
    "post-checkout",
    "post-merge",
    "prepare-commit-msg",
    "pre-merge-commit",
    "pre-rebase",
    "post-commit",
    "post-rewrite",
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-auto-gc",
];
