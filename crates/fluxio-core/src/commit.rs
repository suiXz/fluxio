use std::fmt;
use std::sync::Arc;

use crate::diff::FileChange;

/// Hexadecimal object id of a commit; shared, as a history holds each one several times.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommitId(Arc<str>);

impl CommitId {
    pub fn new(hex: impl Into<String>) -> Self {
        Self(hex.into().into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// First 7 characters, or the whole id if shorter.
    pub fn short(&self) -> &str {
        self.0.get(..7).unwrap_or(&self.0)
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    pub seconds: i64,
    pub offset_minutes: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    pub name: String,
    pub email: String,
    pub time: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: CommitId,
    pub parents: Vec<CommitId>,
    pub author: Signature,
    pub committer: Signature,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDetails {
    pub commit: Commit,
    pub message: String,
    pub changes: Vec<FileChange>,
    /// What the commit is signed with; whether the signature is good is another question.
    pub signed: Option<SigningKind>,
}

/// What makes signatures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigningKind {
    Ssh,
    Gpg,
    /// A format that Fluxio only shows.
    Other,
}
