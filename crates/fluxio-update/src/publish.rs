//! What describes a version to the ones already installed: made with its files, and signed.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::download::describe;
use crate::signature::{PrivateKey, PublicKey};
use crate::{Release, Version};

/// The name of the description, beside the files of the version.
pub const DESCRIPTION: &str = "update.json";

/// How the file of each system ends.
const SYSTEMS: [(&str, &str); 3] = [
    ("macos-aarch64", ".dmg"),
    ("linux-x86_64", ".AppImage"),
    ("windows-x86_64", "-setup.exe"),
];

/// Describes the version whose files are in `folder`, and writes it there.
///
/// It is read again with the key that Fluxio has: a version that no one could install is not made.
pub fn publish(
    folder: &Path,
    version: Version,
    notes: &str,
    key: &PrivateKey,
    known: &PublicKey,
) -> io::Result<()> {
    let mut files = BTreeMap::new();
    for (system, end) in SYSTEMS {
        let entries = std::fs::read_dir(folder)?
            .flatten()
            .map(|entry| entry.path());
        let is_its = |path: &std::path::PathBuf| path.to_string_lossy().ends_with(end);
        let found: Vec<_> = entries.filter(is_its).collect();
        let [file] = found.as_slice() else {
            let message = format!("{} files end with {end}, instead of one", found.len());
            return Err(io::Error::other(message));
        };
        files.insert(system.to_owned(), describe(file)?);
    }
    let text = Release::new(version, notes.trim().into(), files).write(key);
    Release::read(&text, known).map_err(|error| {
        io::Error::other(format!("the versions installed would refuse it: {error}"))
    })?;
    std::fs::write(folder.join(DESCRIPTION), text)
}
