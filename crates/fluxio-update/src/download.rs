//! The file of a release, which gets its name only once it is known to be the right one.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ring::digest::{Context, SHA256};

use crate::{Release, ReleaseFile, Source, UpdateError, Version};

const PIECE: usize = 64 * 1024;

/// Brings the file into `folder`, unless it is there already, and gives its path.
///
/// `heard` gets the number of bytes that have come. Nothing is left after a failure.
pub fn download(
    source: &Source,
    release: &Release,
    system: &str,
    folder: &Path,
    stopped: &AtomicBool,
    heard: impl FnMut(u64),
) -> Result<PathBuf, UpdateError> {
    let file = release.file(system)?;
    let place = folder.join(&file.name);
    if File::open(&place).is_ok_and(|found| check(found, file).is_ok()) {
        return Ok(place);
    }
    std::fs::create_dir_all(folder)?;
    let unfinished = folder.join(format!("{}.part", file.name));
    let done = fetch(source, release.version, file, &unfinished, stopped, heard)
        .and_then(|()| Ok(std::fs::rename(&unfinished, &place)?));
    if done.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    done.map(|()| place)
}

fn fetch(
    source: &Source,
    version: Version,
    file: &ReleaseFile,
    place: &Path,
    stopped: &AtomicBool,
    mut heard: impl FnMut(u64),
) -> Result<(), UpdateError> {
    let mut answer = source.get(&format!("download/v{version}/{}", file.name))?;
    let mut written = File::create(place)?;
    let mut piece = vec![0; PIECE];
    let mut come = 0;
    loop {
        if stopped.load(Ordering::Relaxed) {
            return Err(UpdateError::Stopped);
        }
        let read = match answer.read(&mut piece) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(UpdateError::Unreachable(error.to_string())),
        };
        come += read as u64;
        // A server that never ends must not fill the disk.
        if come > file.size {
            return Err(UpdateError::NotGenuine("the size of the file"));
        }
        written.write_all(&piece[..read])?;
        heard(come);
    }
    written.sync_all()?;
    drop(written);
    // Read again from the disk: this is what will be installed.
    check(File::open(place)?, file)
}

/// Whether this is the file of the release, to the last byte.
fn check(mut found: File, file: &ReleaseFile) -> Result<(), UpdateError> {
    if found.metadata()?.len() != file.size {
        return Err(UpdateError::NotGenuine("the size of the file"));
    }
    let mut sum = Context::new(&SHA256);
    let mut piece = vec![0; PIECE];
    loop {
        match found.read(&mut piece)? {
            0 => break,
            read => sum.update(&piece[..read]),
        }
    }
    match hexadecimal(sum.finish().as_ref()) == file.sha256 {
        true => Ok(()),
        false => Err(UpdateError::NotGenuine("the content of the file")),
    }
}

/// Describes a file that is about to be published.
pub fn describe(path: &Path) -> io::Result<ReleaseFile> {
    let content = std::fs::read(path)?;
    let name = path.file_name().unwrap_or_default();
    Ok(ReleaseFile {
        name: name.to_string_lossy().into_owned(),
        size: content.len() as u64,
        sha256: hexadecimal(ring::digest::digest(&SHA256, &content).as_ref()),
    })
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Removes what earlier downloads left in the folder, except the file to keep.
pub fn clean(folder: &Path, keep: Option<&Path>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if Some(entry.path().as_path()) != keep {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
