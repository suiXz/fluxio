//! The `fluxio` command: a link in `~/.local/bin` to the script that the app carries on macOS, to the
//! AppImage itself on Linux.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use gpui_kit::{App, Global, OperatingSystem};

/// Where the script is in the app.
const SCRIPT: &str = "Contents/Resources/fluxio";
/// How the name of an AppImage of Fluxio starts and ends, in small letters.
const APP_IMAGE: (&str, &str) = ("fluxio", ".appimage");
/// Comment of the script, which `make install` used to copy instead of linking to it.
const SIGNATURE: &str = "# Opens a repository in Fluxio";

/// What the program is given when it starts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// The AppImage it is in, told by `packaging/linux/AppRun`.
    pub app_image: Option<PathBuf>,
    /// The repository to open.
    pub repo: Option<PathBuf>,
}

impl Arguments {
    pub fn read(mut args: impl Iterator<Item = OsString>) -> Self {
        let first = args.next();
        if first.as_deref() != Some("--app-image".as_ref()) {
            let (app_image, repo) = (None, first.map(PathBuf::from));
            return Self { app_image, repo };
        }
        let mut path = || args.next().map(PathBuf::from);
        Self {
            app_image: path().filter(|file| file.is_absolute()),
            repo: path(),
        }
    }
}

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
    fn linking(script: PathBuf, home: &Path) -> Self {
        let link = home.join(".local/bin/fluxio");
        Self { script, link }
    }

    /// `None` when the program does not run from an app, as with `cargo run`.
    pub fn new(program: &Path, home: &Path) -> Option<Self> {
        let app = program.ancestors().nth(3)?;
        let script = app.join(SCRIPT);
        script.is_file().then(|| Self::linking(script, home))
    }

    /// An AppImage opens a repository by itself when it is called `fluxio`. `None` when it already is
    /// what the terminal finds under this name.
    pub fn of_app_image(file: &Path, home: &Path) -> Option<Self> {
        let command = Self::linking(file.to_path_buf(), home);
        (command.link != command.script).then_some(command)
    }

    /// The command of the running app.
    pub fn find() -> Option<Self> {
        Self::new(&std::env::current_exe().ok()?, &crate::host::home()?)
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
                Ok(target) if is_fluxio(&target) => Installed::OtherApp,
                _ => Installed::Foreign,
            };
        }
        match is_old_script(&self.link) {
            true => Installed::OtherApp,
            false => Installed::Foreign,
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

    /// The command opens this app from now on, when it opened another one.
    pub fn follow(&self) -> io::Result<()> {
        match self.installed() {
            Installed::OtherApp => self.install(),
            _ => Ok(()),
        }
    }

    pub fn remove(&self) -> io::Result<()> {
        match self.installed() {
            Installed::ThisApp => std::fs::remove_file(&self.link),
            _ => Ok(()),
        }
    }
}

/// Whether this is what the command of a Fluxio links to.
fn is_fluxio(target: &Path) -> bool {
    let (start, end) = APP_IMAGE;
    let name = target.file_name().unwrap_or_default();
    let name = name.to_string_lossy().to_lowercase();
    target.ends_with(Path::new("Fluxio.app").join(SCRIPT))
        || name.starts_with(start) && name.ends_with(end)
}

/// Whether this file is the script. Only its start is read: it can be a program.
fn is_old_script(file: &Path) -> bool {
    let mut start = Vec::new();
    let read = File::open(file).and_then(|file| file.take(1024).read_to_end(&mut start));
    read.is_ok() && String::from_utf8_lossy(&start).contains(SIGNATURE)
}

/// The file where this shell reads what each new terminal needs.
pub fn profile(shell: &Path, os: OperatingSystem) -> &'static str {
    let shell = shell.file_name().unwrap_or_default();
    match (shell.to_str(), os) {
        (Some("fish"), _) => "~/.config/fish/config.fish",
        (Some("bash"), OperatingSystem::Mac) => "~/.bash_profile",
        (Some("zsh"), _) | (_, OperatingSystem::Mac) => "~/.zshrc",
        _ => "~/.bashrc",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_image_comes_before_the_repository() {
        let file = std::env::temp_dir().join("Fluxio.AppImage");
        let name = file.to_str().unwrap();
        let repo = Some(PathBuf::from("repo"));
        for (args, app_image, repo) in [
            (vec![], None, None),
            (vec!["repo"], None, repo.clone()),
            (vec!["--app-image", name], Some(file.clone()), None),
            (
                vec!["--app-image", name, "repo"],
                Some(file.clone()),
                repo.clone(),
            ),
            // Its content was taken out of the file.
            (vec!["--app-image", "", "repo"], None, repo),
        ] {
            let read = Arguments::read(args.iter().map(OsString::from));
            assert_eq!(read, Arguments { app_image, repo }, "{args:?}");
        }
    }
}
