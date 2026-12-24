//! The files git follows, read from the index.

use fluxio_core::ReadError;
use gix::bstr::ByteSlice;

use crate::convert::backend;

/// Path of every file of the index, once even in conflict, without the submodules.
pub fn tracked(repo: &gix::Repository) -> Result<Vec<String>, ReadError> {
    let index = repo.index_or_empty().map_err(backend)?;
    let files = index.entries().iter().filter(|e| !e.mode.is_submodule());
    let mut paths: Vec<String> = files
        .map(|entry| entry.path(&index).to_str_lossy().into_owned())
        .collect();
    // The versions of a file in conflict follow one another.
    paths.dedup();
    Ok(paths)
}
