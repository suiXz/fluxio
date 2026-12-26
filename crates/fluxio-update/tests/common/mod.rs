//! A release on a server of its own.

use std::collections::BTreeMap;

use fluxio_testkit::FileServer;
use fluxio_update::signature::{PrivateKey, PublicKey};
use fluxio_update::{Release, Source, Version, download};

/// The only system the release has a file for.
pub const SYSTEM: &str = "test-system";
const FILE: &str = "fluxio-1.1.0";

pub struct Published {
    server: FileServer,
    key: PrivateKey,
    description: String,
}

impl Published {
    /// Publishes version 1.1.0, whose file has this content.
    pub fn new(content: &[u8]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(FILE);
        std::fs::write(&file, content).unwrap();
        let files = BTreeMap::from([(SYSTEM.into(), download::describe(&file).unwrap())]);
        let key = PrivateKey::read(&PrivateKey::make().unwrap()).unwrap();
        let release = Release::new(Version(1, 1, 0), "- Faster".into(), files);
        let description = release.write(&key);
        let server = FileServer::start();
        server.put(&format!("/download/v1.1.0/{FILE}"), content);
        server.put("/latest/download/update.json", description.as_bytes());
        Self {
            server,
            key,
            description,
        }
    }

    pub fn source(&self) -> Source {
        let key = PublicKey::read(&self.key.public()).unwrap();
        Source::new(self.server.address(), key)
    }

    pub fn description(&self) -> Vec<u8> {
        self.description.clone().into_bytes()
    }

    pub fn replace(&self, path: &str, content: &[u8]) {
        self.server.put(path, content);
    }

    pub fn remove(&self, path: &str) {
        self.server.remove(path);
    }

    pub fn asked(&self) -> Vec<String> {
        self.server.asked()
    }
}
