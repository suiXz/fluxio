//! Whose name is on the commits, in the settings git keeps for every repository of the user.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::actions::GitFailure;
use crate::process::{self, Stop};
use crate::programs::TerminalEnv;

/// A name and an email address; empty when git has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

impl Identity {
    pub fn is_complete(&self) -> bool {
        !self.name.is_empty() && !self.email.is_empty()
    }
}

/// The settings of the user's git, outside of any repository.
#[derive(Clone, Debug)]
pub struct UserConfig {
    pub program: PathBuf,
    pub env: TerminalEnv,
}

impl UserConfig {
    pub fn identity(&self) -> Identity {
        Identity {
            name: self.get("user.name"),
            email: self.get("user.email"),
        }
    }

    /// Writes what is not empty and differs from what git already has.
    pub fn set_identity(&self, identity: &Identity) -> Result<(), GitFailure> {
        let known = self.identity();
        let values = [
            ("user.name", &identity.name, &known.name),
            ("user.email", &identity.email, &known.email),
        ];
        for (key, value, before) in values {
            if !value.is_empty() && value != before {
                self.set(key, value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn command(&self, folder: &Path) -> Command {
        process::git(&self.program, &self.env, folder)
    }

    pub(crate) fn is_on(&self, key: &str) -> bool {
        let mut command = self.command(Path::new("/"));
        command.args(["config", "--type=bool", "--get", key]);
        command
            .output()
            .is_ok_and(|said| said.stdout.trim_ascii() == b"true")
    }

    pub(crate) fn get(&self, key: &str) -> String {
        let mut command = self.command(Path::new("/"));
        command.args(["config", "--get", key]);
        let said = command.output().ok().filter(|said| said.status.success());
        said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned())
            .unwrap_or_default()
    }

    pub(crate) fn set(&self, key: &str, value: &str) -> Result<(), GitFailure> {
        let mut command = self.command(Path::new("/"));
        command.args(["config", "--global", "--replace-all", "--", key, value]);
        let never = AtomicBool::new(false);
        process::run(&mut command, None, &never, false, Stop::Kill, |_| {}).map(drop)
    }
}
