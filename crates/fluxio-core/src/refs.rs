use crate::commit::CommitId;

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
