//! The `fluxio` command: a link in `~/.local/bin` to the script that the app carries.

use std::io;
use std::path::{Component, Path, PathBuf};

use gpui_kit::{App, Global};

/// Where the script is in the app.
const SCRIPT: &str = "Contents/Resources/fluxio";
/// Comment of the script, which `make install` used to copy instead of linking to it.
const SIGNATURE: &str = "# Opens a repository in Fluxio";

/// What is at the place of the command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installed {
    Nothing,
    /// The command, for this app.
    ThisApp,
    /// The command, for another copy of Fluxio.
    OtherApp,
    /// A file that is not ours, never replaced.
    Foreign,
}

/// The script of the running app and the link to it; replaced in tests.
#[derive(Clone, Debug)]
pub struct CommandLine {
    script: PathBuf,
    link: PathBuf,
}

impl Global for CommandLine {}

impl CommandLine {
    /// `None` when the program does not run from an app, as with `cargo run`.
    pub fn new(program: &Path, home: &Path) -> Option<Self> {
        let app = program.ancestors().nth(3)?;
        let script = app.join(SCRIPT);
        script.is_file().then(|| Self {
            script,
            link: home.join(".local/bin/fluxio"),
        })
    }

    /// The command of the running app.
    pub fn find() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        Self::new(&program, Path::new(&std::env::var_os("HOME")?))
    }

    pub fn link(&self) -> &Path {
        &self.link
    }

    pub fn folder(&self) -> &Path {
        self.link.parent().unwrap_or(&self.link)
    }

    /// Opened from the disk image, or moved by macOS to a place that will not last.
    pub fn is_app_misplaced(&self) -> bool {
        self.script.starts_with("/Volumes")
            || self
                .script
                .components()
                .any(|part| part == Component::Normal("AppTranslocation".as_ref()))
    }

    pub fn installed(&self) -> Installed {
        let Ok(metadata) = self.link.symlink_metadata() else {
            return Installed::Nothing;
        };
        if metadata.is_symlink() {
            return match self.link.read_link() {
                Ok(target) if target == self.script => Installed::ThisApp,
                Ok(target) if target.ends_with(Path::new("Fluxio.app").join(SCRIPT)) => {
                    Installed::OtherApp
                }
                _ => Installed::Foreign,
            };
        }
        let ours = std::fs::read_to_string(&self.link).is_ok_and(|text| text.contains(SIGNATURE));
        if ours {
            Installed::OtherApp
        } else {
            Installed::Foreign
        }
    }

    /// Links the command to this app, in place of the one of another Fluxio.
    pub fn install(&self) -> io::Result<()> {
        std::fs::create_dir_all(self.folder())?;
        match self.installed() {
            Installed::ThisApp => return Ok(()),
            Installed::OtherApp => std::fs::remove_file(&self.link)?,
            // A foreign file makes the link fail: nothing is replaced.
            Installed::Nothing | Installed::Foreign => {}
        }
        link(&self.script, &self.link)
    }

    pub fn remove(&self) -> io::Result<()> {
        match self.installed() {
            Installed::ThisApp => std::fs::remove_file(&self.link),
            _ => Ok(()),
        }
    }
}

#[cfg(unix)]
fn link(script: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(script, link)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The command of the running app, if it can have one.
pub fn command_line(cx: &App) -> Option<CommandLine> {
    cx.try_global::<CommandLine>().cloned()
}
