use crate::commit::{CommitId, Signature};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefKind {
    LocalBranch,
    RemoteBranch { remote: String },
    Tag,
    Stash,
}

/// A named pointer to a commit: `name` is short ("origin/main", "stash@{0}"), `full_name` is the ref path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitRef {
    pub name: String,
    pub full_name: String,
    pub kind: RefKind,
    pub target: CommitId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Branch { name: String, target: CommitId },
    Detached { target: CommitId },
    Unborn { name: String },
}

impl Head {
    pub fn target(&self) -> Option<&CommitId> {
        match self {
            Head::Branch { target, .. } | Head::Detached { target } => Some(target),
            Head::Unborn { .. } => None,
        }
    }
}

/// A remote of the settings, with its addresses as they are written there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub addresses: Vec<String>,
    /// Empty when pushes go where fetches come from.
    pub push_addresses: Vec<String>,
    /// The branch a clone checks out, when a clone or the user has said it.
    pub default_branch: Option<String>,
}

impl Remote {
    /// Where fetches come from.
    pub fn address(&self) -> Option<&str> {
        self.addresses.first().map(String::as_str)
    }

    /// Where pushes go, when it is somewhere else.
    pub fn push_address(&self) -> Option<&str> {
        let push = self.push_addresses.first().map(String::as_str);
        push.filter(|push| Some(*push) != self.address())
    }

    /// Whether `branch`, such as "origin/main", is one of its own.
    pub fn holds(&self, branch: &str) -> bool {
        let rest = branch.strip_prefix(self.name.as_str());
        rest.is_some_and(|rest| rest.starts_with('/'))
    }
}

/// How a local branch relates to the remotes, as set in the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tracking {
    pub branch: String,
    /// Remote branch it follows, which may not exist any more.
    pub upstream: Option<Upstream>,
    /// `None` without any remote.
    pub push: Option<PushTarget>,
}

/// A followed remote branch, as seen here: "origin/main", "refs/remotes/origin/main".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    pub remote: String,
    pub name: String,
    pub full_name: String,
    /// Its name on the remote: "main".
    pub branch: String,
}

/// Where a push sends a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub remote: String,
    /// Name of the branch on the remote.
    pub branch: String,
    /// Whether the local branch follows that one from then on.
    pub follow: bool,
}

/// A tag as git stores it: `object` is the tag object of an annotated tag, or the commit of a
/// lightweight one; `commit` is `None` when it leads to something else than a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagInfo {
    pub name: String,
    pub object: CommitId,
    pub commit: Option<CommitId>,
    pub annotation: Option<Annotation>,
}

/// What an annotated tag says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    /// Missing in some very old tags.
    pub tagger: Option<Signature>,
    pub message: String,
    /// Whether the tag carries a signature; it is not checked.
    pub signed: bool,
}
