//! Writing a file of a commit somewhere else.

use std::fs::File;
use std::path::Path;
use std::process::Stdio;

use fluxio_core::CommitId;

use crate::actions::{Git, GitFailure};
use crate::discard::{beside, unusable};

impl Git {
    /// Writes the file as a checkout would, large ones included; `to` is replaced once it is ready.
    pub(crate) fn save_copy(
        &self,
        commit: &CommitId,
        path: &str,
        to: &Path,
    ) -> Result<(), GitFailure> {
        let ready = beside(to)?;
        let object = format!("{commit}:{path}");
        let written = self
            .write_output(&["cat-file", "--filters", &object], &ready)
            .and_then(|()| std::fs::rename(&ready, to).map_err(unusable));
        if written.is_err() {
            let _ = std::fs::remove_file(&ready);
        }
        written
    }

    /// Runs git, whose output goes to a new file, whatever its size.
    pub(crate) fn write_output(&self, args: &[&str], file: &Path) -> Result<(), GitFailure> {
        let out = File::create_new(file).map_err(unusable)?;
        let mut command = self.command();
        command.args(args).stdout(out).stderr(Stdio::piped());
        let said = command.output().map_err(unusable)?;
        match said.status.success() {
            true => Ok(()),
            false => Err(GitFailure {
                message: String::from_utf8_lossy(&said.stderr).trim().to_owned(),
                ..Default::default()
            }),
        }
    }
}
