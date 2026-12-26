//! Updates of Fluxio: which version is the last one, and its file, checked before it is used.
//!
//! Each release carries one small signed file, `update.json`, read at an address that never changes.
//! Only the owner of the private key can write one that Fluxio accepts.

pub mod download;
pub mod install;
pub mod publish;
pub mod release;
pub mod signature;
pub mod source;
pub mod version;

pub use install::{Installation, Obstacle, Ready};
pub use release::{Release, ReleaseFile};
pub use source::Source;
pub use version::Version;

/// Why there is no update to install.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// No network, or the server did not answer as it should.
    #[error("cannot reach the server: {0}")]
    Unreachable(String),
    /// What came is not what was published.
    #[error("this is not what was published: {0}")]
    NotGenuine(&'static str),
    /// The release has nothing for this system.
    #[error("nothing for this system")]
    NoFile,
    /// The disk refused.
    #[error(transparent)]
    Disk(#[from] std::io::Error),
    #[error("stopped")]
    Stopped,
}

impl From<reqwest::Error> for UpdateError {
    fn from(error: reqwest::Error) -> Self {
        UpdateError::Unreachable(error.to_string())
    }
}
