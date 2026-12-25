//! What is checked before git runs: names and ids it could read as options, and what was shown.

use fluxio_core::CommitId;

use super::facts::Seen;
use super::{Git, GitAction, GitFailure, GitProblem};

/// Refuses names and ids git could read as options, before anything runs.
pub(crate) fn check_names(action: &GitAction) -> Result<(), GitFailure> {
    let facts = action.facts();
    // A repository can hold any name: one like an option must not reach git.
    if let Some(name) = facts.names.iter().find(|name| !is_branch_name(name)) {
        return Err(GitProblem::InvalidName(name.to_string()).into());
    }
    facts.ids.into_iter().try_for_each(check_id)
}

/// Refuses an id git could read as an option.
pub(crate) fn check_id(id: &CommitId) -> Result<(), GitFailure> {
    match is_commit_id(id) {
        true => Ok(()),
        false => Err(GitProblem::InvalidName(id.to_string()).into()),
    }
}

/// Whether this is a full hexadecimal object id, never read as an option.
fn is_commit_id(id: &CommitId) -> bool {
    let id = id.as_str();
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether git accepts this name for a branch.
pub fn is_branch_name(name: &str) -> bool {
    let valid = gix::validate::reference::name_partial(name.into()).is_ok();
    valid && !name.starts_with('-') && name != "HEAD"
}

impl Git {
    /// Refuses an action once a branch or a tag is not as it was shown any more.
    pub(super) fn check_seen(&self, action: &GitAction) -> Result<(), GitFailure> {
        let Some(seen) = action.facts().seen else {
            return Ok(());
        };
        // For an annotated tag, its tag object.
        let object = |name: &str| {
            let id = self.read(&["rev-parse", "--verify", "--quiet", name]);
            id.map(CommitId::new)
        };
        let head = || object("HEAD");
        let branch = |name: &str| object(&format!("refs/heads/{name}"));
        let tag = |name: &str| object(&format!("refs/tags/{name}"));
        let (still, problem) = match seen {
            Seen::Current(name) => (self.is_on(name), GitProblem::OtherBranch),
            Seen::CurrentAt(name, id) => (
                self.is_on(name) && head().as_ref() == id,
                GitProblem::HeadMoved,
            ),
            Seen::Head(id) => (head().as_ref() == Some(id), GitProblem::HeadMoved),
            Seen::Branch(name, id) => (branch(name).as_ref() == Some(id), GitProblem::HeadMoved),
            Seen::Tag(name, id) => (tag(name).as_ref() == Some(id), GitProblem::TagMoved),
            Seen::NoTag(name) => (tag(name).is_none(), GitProblem::TagExists),
        };
        match still {
            true => Ok(()),
            false => Err(problem.into()),
        }
    }
}
