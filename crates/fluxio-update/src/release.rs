//! What a release says of itself, in `update.json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::signature::{PrivateKey, PublicKey};
use crate::{UpdateError, Version};

/// A published version, whose signature was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// What changed, in Markdown.
    pub notes: String,
    files: BTreeMap<String, ReleaseFile>,
}

/// What people download for one system.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseFile {
    pub name: String,
    /// In bytes.
    pub size: u64,
    /// In small hexadecimal letters.
    pub sha256: String,
}

/// The file itself: the text that was signed goes as it is, in one piece with its signature.
#[derive(Serialize, Deserialize)]
struct Envelope {
    release: String,
    signature: String,
}

#[derive(Serialize, Deserialize)]
struct Content {
    version: String,
    #[serde(default)]
    notes: String,
    files: BTreeMap<String, ReleaseFile>,
}

/// The system this program runs on, as releases name it: `macos-aarch64`.
pub fn this_system() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Release {
    pub fn new(version: Version, notes: String, files: BTreeMap<String, ReleaseFile>) -> Self {
        Self {
            version,
            notes,
            files,
        }
    }

    /// Reads `update.json`; nothing of it is looked at before its signature.
    pub fn read(text: &str, key: &PublicKey) -> Result<Self, UpdateError> {
        let envelope: Envelope = serde_json::from_str(text)
            .map_err(|_| UpdateError::NotGenuine("the description of the release"))?;
        if !key.signed(&envelope.release, &envelope.signature) {
            return Err(UpdateError::NotGenuine("the signature"));
        }
        let content: Content = serde_json::from_str(&envelope.release)
            .map_err(|_| UpdateError::NotGenuine("the content of the release"))?;
        let version = content.version.parse();
        let version = version.map_err(|_| UpdateError::NotGenuine("the version"))?;
        if !content.files.values().all(ReleaseFile::is_plain) {
            return Err(UpdateError::NotGenuine("the name of a file"));
        }
        Ok(Self::new(version, content.notes, content.files))
    }

    /// Writes `update.json`.
    pub fn write(&self, key: &PrivateKey) -> String {
        let content = Content {
            version: self.version.to_string(),
            notes: self.notes.clone(),
            files: self.files.clone(),
        };
        let release = serde_json::to_string(&content).expect("text and numbers");
        let signature = key.sign(&release);
        let envelope = Envelope { release, signature };
        serde_json::to_string(&envelope).expect("two texts")
    }

    /// The file for a system named as `this_system` does.
    pub fn file(&self, system: &str) -> Result<&ReleaseFile, UpdateError> {
        self.files.get(system).ok_or(UpdateError::NoFile)
    }
}

impl ReleaseFile {
    /// A name that stays in the folder it is given, on every system.
    fn is_plain(&self) -> bool {
        let is_allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        !self.name.starts_with('.') && !self.name.is_empty() && self.name.chars().all(is_allowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> PrivateKey {
        PrivateKey::read(&PrivateKey::make().unwrap()).unwrap()
    }

    fn release(name: &str) -> Release {
        let file = ReleaseFile {
            name: name.into(),
            size: 3,
            sha256: "00".into(),
        };
        let files = BTreeMap::from([("macos-aarch64".into(), file)]);
        Release::new(Version(1, 1, 0), "- Faster".into(), files)
    }

    #[test]
    fn a_release_is_read_as_it_was_written() {
        let key = key();
        let public = PublicKey::read(&key.public()).unwrap();
        let written = release("Fluxio-1.1.0-arm64.dmg");
        let read = Release::read(&written.write(&key), &public).unwrap();
        assert_eq!(read, written);
        assert_eq!(read.file("macos-aarch64").unwrap().size, 3);
        let missing = read.file("plan9-mips");
        assert!(matches!(missing, Err(UpdateError::NoFile)));
    }

    #[test]
    fn a_release_changed_after_its_signature_is_refused() {
        let key = key();
        let public = PublicKey::read(&key.public()).unwrap();
        let changed = release("Fluxio.dmg").write(&key).replace("1.1.0", "9.9.9");
        let read = Release::read(&changed, &public);
        assert!(matches!(
            read,
            Err(UpdateError::NotGenuine("the signature"))
        ));
        assert!(Release::read("<html>", &public).is_err());
    }

    #[test]
    fn a_file_cannot_be_written_elsewhere() {
        let key = key();
        let public = PublicKey::read(&key.public()).unwrap();
        for name in ["", "../a", "/etc/a", "a/b", r"a\b", "C:a", ".hidden"] {
            let read = Release::read(&release(name).write(&key), &public);
            assert!(matches!(read, Err(UpdateError::NotGenuine(_))), "{name}");
        }
    }
}
