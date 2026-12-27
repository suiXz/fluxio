//! Reading and writing a file of the working folder while it is edited, without changing what the
//! user did not type.

use std::fs::Metadata;
use std::io;
use std::ops::Range;
use std::path::Path;

use fluxio_core::FileDiff;
use gix::diff::blob::InternedInput;

use crate::diff::{Contents, line_diff};
use crate::discard::random_name;

/// Larger files are for another application.
pub const MAX_EDITED_BYTES: u64 = 5 * 1024 * 1024;

const BOM: &str = "\u{feff}";

/// Why a file is not for the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotEditable {
    /// Its size in bytes.
    TooLarge(u64),
    Binary,
    /// A text in another encoding than UTF-8.
    OtherEncoding,
    /// A link to another file.
    Link,
    /// No longer there, or not a file.
    Missing,
    /// The system did not let it be read.
    Unreadable,
}

/// The text of a file with `\n` at the end of every line, and how the file writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditedFile {
    pub text: String,
    has_bom: bool,
    endings: Endings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Endings {
    Lf,
    CrLf,
    /// For each line, whether it ends with `\r\n`.
    Mixed(Vec<bool>),
}

/// Lines that differ between two texts: the old ones, then the ones in their place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedLines {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

impl EditedFile {
    /// The bytes of a file, and its text.
    pub fn read(file: &Path) -> Result<(Vec<u8>, Self), NotEditable> {
        let data = plain_file(file)?;
        if data.len() > MAX_EDITED_BYTES {
            return Err(NotEditable::TooLarge(data.len()));
        }
        let bytes = std::fs::read(file).map_err(|_| NotEditable::Unreadable)?;
        let text = Self::new(&bytes)?;
        Ok((bytes, text))
    }

    pub fn new(bytes: &[u8]) -> Result<Self, NotEditable> {
        if bytes.contains(&0) {
            return Err(NotEditable::Binary);
        }
        let whole = std::str::from_utf8(bytes).map_err(|_| NotEditable::OtherEncoding)?;
        let (has_bom, content) = match whole.strip_prefix(BOM) {
            Some(content) => (true, content),
            None => (false, whole),
        };
        let endings = Endings::of(content);
        let text = content.replace("\r\n", "\n");
        Ok(Self {
            text,
            has_bom,
            endings,
        })
    }

    /// The bytes of `text`, written the way this file was.
    pub fn encode(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\n");
        let mut bytes = Vec::with_capacity(text.len() + BOM.len());
        if self.has_bom {
            bytes.extend_from_slice(BOM.as_bytes());
        }
        match &self.endings {
            Endings::Lf => bytes.extend_from_slice(text.as_bytes()),
            Endings::CrLf => bytes.extend_from_slice(text.replace('\n', "\r\n").as_bytes()),
            Endings::Mixed(old) => {
                let endings = carried(old, &self.text, &text);
                for (line, is_crlf) in text.split_inclusive('\n').zip(endings) {
                    match line.strip_suffix('\n') {
                        Some(content) if is_crlf => {
                            bytes.extend_from_slice(content.as_bytes());
                            bytes.extend_from_slice(b"\r\n");
                        }
                        _ => bytes.extend_from_slice(line.as_bytes()),
                    }
                }
            }
        }
        bytes
    }
}

impl Endings {
    fn of(text: &str) -> Self {
        let lines = text.split_inclusive('\n').filter(|l| l.ends_with('\n'));
        let crlf: Vec<bool> = lines.map(|line| line.ends_with("\r\n")).collect();
        match (crlf.contains(&true), crlf.contains(&false)) {
            (false, _) => Self::Lf,
            (true, false) => Self::CrLf,
            (true, true) => Self::Mixed(crlf),
        }
    }
}

/// The ending of each new line: the one it had, else the one of the line before it.
fn carried(old: &[bool], before: &str, after: &str) -> Vec<bool> {
    let before: Vec<&str> = before.lines().collect();
    let after: Vec<&str> = after.lines().collect();
    let first = old.first().copied().unwrap_or_default();
    let mut endings = Vec::with_capacity(after.len());
    let mut at = 0;
    for change in changed_lines(&before, &after) {
        endings.extend(kept(old, at..change.old.start, first));
        let last = endings.last().copied().unwrap_or(first);
        let replaced = change.old.clone().map(|line| old.get(line).copied());
        let replaced = replaced.chain(std::iter::repeat(None));
        let mut current = last;
        for ending in replaced.take(change.new.len()) {
            current = ending.unwrap_or(current);
            endings.push(current);
        }
        at = change.old.end;
    }
    let rest = after.len() - endings.len();
    endings.extend(kept(old, at..at + rest, first));
    endings
}

/// The endings of lines that did not change; a last line may have had none.
fn kept(old: &[bool], lines: Range<usize>, first: bool) -> impl Iterator<Item = bool> {
    let last = old.last().copied().unwrap_or(first);
    lines.map(move |line| old.get(line).copied().unwrap_or(last))
}

/// Lines added, removed or changed from `old` to `new`, in order.
pub fn changed_lines<T: AsRef<str>, U: AsRef<str>>(old: &[T], new: &[U]) -> Vec<ChangedLines> {
    let mut input = InternedInput::default();
    input.update_before(old.iter().map(|line| line.as_ref().as_bytes()));
    input.update_after(new.iter().map(|line| line.as_ref().as_bytes()));
    let lines = |range: Range<u32>| range.start as usize..range.end as usize;
    line_diff(&input)
        .hunks()
        .map(|hunk| ChangedLines {
            old: lines(hunk.before),
            new: lines(hunk.after),
        })
        .collect()
}

/// What changes from one text to another, shown like the changes of a file.
pub fn text_diff(path: &str, old: &str, new: &str) -> FileDiff {
    Contents::Text(old.to_owned(), new.to_owned()).diff(path.to_owned(), None)
}

/// Puts `bytes` in the place of a file, at once: it is never half written, and keeps its rights.
pub fn replace_file(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let rights = match file.symlink_metadata() {
        Ok(data) if !data.is_file() => return Err(io::ErrorKind::InvalidInput.into()),
        Ok(data) if data.permissions().readonly() => {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(data) => Some(data.permissions()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let name = random_name(".fluxio-edit").map_err(|err| io::Error::other(err.message))?;
    let ready = file.with_file_name(name);
    let written = std::fs::write(&ready, bytes)
        .and_then(|()| match rights {
            Some(rights) => std::fs::set_permissions(&ready, rights),
            None => Ok(()),
        })
        .and_then(|()| std::fs::rename(&ready, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&ready);
    }
    written
}

fn plain_file(file: &Path) -> Result<Metadata, NotEditable> {
    match file.symlink_metadata() {
        Ok(data) if data.is_symlink() => Err(NotEditable::Link),
        Ok(data) if data.is_file() => Ok(data),
        Ok(_) => Err(NotEditable::Missing),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(NotEditable::Missing),
        Err(_) => Err(NotEditable::Unreadable),
    }
}
