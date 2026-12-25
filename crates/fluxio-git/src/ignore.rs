//! Adds a line to the `.gitignore` at the top of a repository, and takes it back.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

const FILE: &str = ".gitignore";

/// Which new files are ignored, from one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoreScope {
    File,
    /// Every file with the same extension.
    Extension,
    /// Everything in its folder.
    Folder,
}

impl IgnoreScope {
    pub const ALL: [IgnoreScope; 3] = [
        IgnoreScope::File,
        IgnoreScope::Extension,
        IgnoreScope::Folder,
    ];

    /// The extension or the folder of `path`, as shown; none when it has not any.
    pub fn target(self, path: &str) -> Option<&str> {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        match self {
            IgnoreScope::File => Some(name),
            IgnoreScope::Extension => {
                let (stem, extension) = name.rsplit_once('.')?;
                (!stem.is_empty() && !extension.is_empty()).then_some(extension)
            }
            IgnoreScope::Folder => (!folder.is_empty()).then_some(folder),
        }
    }

    /// The line to write for `path`, given from the top of the repository.
    pub fn line(self, path: &str) -> Option<String> {
        let target = self.target(path)?;
        Some(match self {
            // The first `/` aims at this one alone, not at its namesakes in other folders.
            IgnoreScope::File => format!("/{}", escape(path)),
            IgnoreScope::Extension => format!("*.{}", escape(target)),
            IgnoreScope::Folder => format!("/{}/", escape(target)),
        })
    }
}

/// Keeps git from reading a name as a pattern, or from dropping the spaces at its end.
fn escape(name: &str) -> String {
    let kept = name.trim_end_matches(' ');
    let mut escaped = String::with_capacity(name.len());
    for c in kept.chars() {
        if matches!(c, '\\' | '*' | '?' | '[') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped.extend(std::iter::repeat_n("\\ ", name.len() - kept.len()));
    escaped
}

/// A line added to a `.gitignore`, with what it takes to undo it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedRule {
    file: PathBuf,
    /// None when there was no file.
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl AddedRule {
    /// Adds `line` at the end of the file, created if needed.
    pub fn add(root: &Path, line: &str) -> Result<AddedRule> {
        // One line is one rule: such a name cannot be written.
        if line.contains(['\n', '\r']) {
            return Err(Error::new(ErrorKind::InvalidInput, "line break in a name"));
        }
        let file = root.join(FILE);
        // Git does not follow a link there, and it could lead out of the repository.
        if file.is_symlink() {
            return Err(Error::new(ErrorKind::InvalidInput, "a symbolic link"));
        }
        let before = read(&file)?;
        let mut after = before.clone().unwrap_or_default();
        let end: &[u8] = match after.windows(2).any(|pair| pair == b"\r\n") {
            true => b"\r\n",
            false => b"\n",
        };
        if !after.is_empty() && !after.ends_with(b"\n") {
            after.extend_from_slice(end);
        }
        after.extend_from_slice(line.as_bytes());
        after.extend_from_slice(end);
        std::fs::write(&file, &after)?;
        Ok(AddedRule {
            file,
            before,
            after,
        })
    }

    /// Puts the file back as it was; false when it has changed since, and is left alone.
    pub fn undo(&self) -> Result<bool> {
        if self.file.is_symlink() || read(&self.file)?.as_ref() != Some(&self.after) {
            return Ok(false);
        }
        match &self.before {
            Some(before) => std::fs::write(&self.file, before)?,
            None => std::fs::remove_file(&self.file)?,
        }
        Ok(true)
    }
}

fn read(file: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(file) {
        Ok(content) => Ok(Some(content)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}
