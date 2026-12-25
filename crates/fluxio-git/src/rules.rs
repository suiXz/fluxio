//! Files of rules that git reads, one on each line: `.gitignore` and `.gitattributes`.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// Which files a rule is for, from one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleScope {
    File,
    /// Every file with the same extension.
    Extension,
    /// Everything in its folder.
    Folder,
}

impl RuleScope {
    pub const ALL: [RuleScope; 3] = [RuleScope::File, RuleScope::Extension, RuleScope::Folder];

    /// The extension or the folder of `path`, as shown; none when it has not any.
    pub fn target(self, path: &str) -> Option<&str> {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        match self {
            RuleScope::File => Some(name),
            RuleScope::Extension => {
                let (stem, extension) = name.rsplit_once('.')?;
                (!stem.is_empty() && !extension.is_empty()).then_some(extension)
            }
            RuleScope::Folder => (!folder.is_empty()).then_some(folder),
        }
    }
}

/// A file of rules that was changed, with what it takes to undo it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleChange {
    file: PathBuf,
    /// None when there was no file.
    before: Option<Vec<u8>>,
    after: Vec<u8>,
}

impl RuleChange {
    /// Adds `line` at the end of the file, created if needed.
    pub(crate) fn add(file: PathBuf, line: &str) -> Result<RuleChange> {
        // One line is one rule: such a name cannot be written.
        if line.contains(['\n', '\r']) {
            return Err(Error::new(ErrorKind::InvalidInput, "line break in a name"));
        }
        refuse_link(&file)?;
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
        Ok(RuleChange {
            file,
            before,
            after,
        })
    }

    /// Removes the lines that `goes` picks.
    pub(crate) fn remove(file: PathBuf, goes: impl Fn(&[u8]) -> bool) -> Result<RuleChange> {
        refuse_link(&file)?;
        let before = read(&file)?.unwrap_or_default();
        let lines = before.split_inclusive(|byte| *byte == b'\n');
        let after = lines
            .filter(|line| !goes(line))
            .flatten()
            .copied()
            .collect();
        std::fs::write(&file, &after)?;
        Ok(RuleChange {
            file,
            before: Some(before),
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

/// Git does not follow a link there, and it could lead out of the repository.
fn refuse_link(file: &Path) -> Result<()> {
    match file.is_symlink() {
        true => Err(Error::new(ErrorKind::InvalidInput, "a symbolic link")),
        false => Ok(()),
    }
}
