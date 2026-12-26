//! Where the releases are.

use std::io::Read;
use std::time::Duration;

use reqwest::blocking::{Client, Response};

use crate::signature::PublicKey;
use crate::{Release, UpdateError};

/// Far more than a release has to say.
const MAX_DESCRIPTION: u64 = 1024 * 1024;
/// How long the server may stay silent.
const PATIENCE: Duration = Duration::from_secs(30);

/// The releases of a project, and the key of the one who publishes them.
#[derive(Clone, Debug)]
pub struct Source {
    address: String,
    key: PublicKey,
}

impl Source {
    /// `address` is the page of the releases, such as `https://github.com/someone/project/releases`.
    pub fn new(address: impl Into<String>, key: PublicKey) -> Self {
        let address = address.into();
        Self { address, key }
    }

    /// The last version published. The server is told nothing of this computer.
    pub fn latest(&self) -> Result<Release, UpdateError> {
        let answer = self.get("latest/download/update.json")?;
        let mut text = String::new();
        let read = answer.take(MAX_DESCRIPTION).read_to_string(&mut text);
        read.map_err(|error| UpdateError::Unreachable(error.to_string()))?;
        Release::read(&text, &self.key)
    }

    /// Asks for a page under the one of the releases.
    pub(crate) fn get(&self, path: &str) -> Result<Response, UpdateError> {
        let client = Client::builder()
            .user_agent("Fluxio")
            .timeout(PATIENCE)
            // GitHub sends to another server, which has to be as safe; only a test goes without.
            .https_only(self.address.starts_with("https://"))
            .build()?;
        let answer = client.get(format!("{}/{path}", self.address)).send()?;
        Ok(answer.error_for_status()?)
    }
}
