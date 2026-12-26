//! Both versions of a file as they are, to show the ones that are not text.

use std::path::{Path, PathBuf};

use fluxio_core::{DiffSource, FileVersions, ReadError, WholeFile};

use crate::convert::backend;
use crate::diff::{self, Side};
use crate::lfs;
use crate::now;
use crate::on_demand;
use crate::working::{self, Terminal};

/// Files larger than this are not read.
const MAX_SIZE: u64 = 256 * 1024 * 1024;

/// Where a version is.
pub(crate) enum Stored {
    Git(gix::ObjectId),
    /// In the work tree.
    Disk(PathBuf),
}

impl Stored {
    /// Nothing for a submodule, which is not a file.
    pub(crate) fn of(side: Side) -> Option<Self> {
        (!side.is_submodule).then_some(Self::Git(side.id))
    }
}

pub fn read(
    mut repo: gix::Repository,
    terminal: Terminal,
    source: &DiffSource,
    path: &str,
) -> Result<FileVersions, ReadError> {
    let [old, new] = match source {
        DiffSource::Commit(id) => diff::sides(&repo, id, path)?,
        DiffSource::Between(base, target) => diff::compared_sides(&repo, base, target, path)?,
        DiffSource::Now { from, backwards } => {
            working::make_safe(&mut repo, terminal)?;
            now::sides(&repo, from, *backwards, path)?
        }
        DiffSource::Working(area) => {
            working::make_safe(&mut repo, terminal)?;
            working::sides(&repo, *area, path)?
        }
    };
    let files = [&old, &new].into_iter().flatten();
    let files = files.filter_map(|stored| match stored {
        Stored::Git(id) => Some(*id),
        Stored::Disk(_) => None,
    });
    on_demand::need(&repo, files)?;
    let whole = |stored: Option<Stored>| stored.map(|stored| whole(&repo, stored)).transpose();
    Ok(FileVersions {
        old: whole(old)?.flatten(),
        new: whole(new)?.flatten(),
    })
}

fn whole(repo: &gix::Repository, stored: Stored) -> Result<Option<WholeFile>, ReadError> {
    let data = match stored {
        Stored::Git(id) => {
            let size = repo.find_header(id).map_err(backend)?.size();
            if size > MAX_SIZE {
                return Ok(Some(WholeFile::TooLarge(size)));
            }
            repo.find_blob(id).map_err(backend)?.take_data()
        }
        Stored::Disk(file) => match on_disk(&file) {
            Some(WholeFile::Here(data)) => data,
            other => return Ok(other),
        },
    };
    let Some(size) = lfs::pointed_size(&data) else {
        return Ok(Some(WholeFile::Here(data)));
    };
    let downloaded = lfs::object(repo, &data).and_then(|file| on_disk(&file));
    let pointer = data;
    Ok(downloaded.or(Some(WholeFile::NotDownloaded { size, pointer })))
}

/// Nothing for a file that has just gone, a link or a folder.
fn on_disk(file: &Path) -> Option<WholeFile> {
    let metadata = file
        .symlink_metadata()
        .ok()
        .filter(|found| found.is_file())?;
    match metadata.len() {
        size if size > MAX_SIZE => Some(WholeFile::TooLarge(size)),
        _ => std::fs::read(file).ok().map(WholeFile::Here),
    }
}
