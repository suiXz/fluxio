//! The applications each system has, and how they are asked to open a file or a folder.

pub(super) mod desktop_entry;
pub(super) mod linux;
mod mac;
mod windows;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use super::System;

/// What an application is wanted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppKind {
    /// Opens files.
    Editor,
    /// Opens folders.
    Terminal,
}

/// A program to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Where it starts, when that is what tells it the folder to open.
    pub folder: Option<PathBuf>,
}

/// An argument of an application: some text, then what it opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Arg {
    text: OsString,
    target: Option<Target>,
}

/// How an application is told what it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Path,
    /// A `file:` address.
    Address,
}

impl Arg {
    const TARGET: Self = Self {
        text: OsString::new(),
        target: Some(Target::Path),
    };

    fn text(text: impl Into<OsString>) -> Self {
        let (text, target) = (text.into(), None);
        Self { text, target }
    }

    fn with(&self, target: &Path) -> OsString {
        let mut arg = self.text.clone();
        match self.target {
            Some(Target::Path) => arg.push(target),
            Some(Target::Address) => arg.push(address(target)),
            None => {}
        }
        arg
    }
}

/// The `file:` address of a path.
fn address(path: &Path) -> String {
    let bytes = path.as_os_str().as_encoded_bytes().iter();
    let written = bytes.map(|&byte| match byte {
        b'/' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
        _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    });
    format!("file://{}", written.collect::<String>())
}

/// An application of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalApp {
    /// What Settings keeps: the name of a known application, the path of another one.
    pub key: String,
    /// What the user reads.
    pub name: String,
    /// What the user can pick to choose it.
    path: PathBuf,
    program: PathBuf,
    args: Vec<Arg>,
}

impl ExternalApp {
    /// A program that is told what it opens, or that starts there when it opens a folder.
    fn program(kind: AppKind, name: &str, path: &Path) -> Self {
        Self {
            key: name.to_owned(),
            name: name.to_owned(),
            path: path.to_path_buf(),
            program: path.to_path_buf(),
            args: match kind {
                AppKind::Editor => vec![Arg::TARGET],
                AppKind::Terminal => Vec::new(),
            },
        }
    }

    /// Whether Settings keeps this one: a known application can also be picked by its path.
    pub fn is(&self, kept: &str) -> bool {
        self.key == kept || self.path == Path::new(kept)
    }

    /// What opens this file or this folder in it.
    pub fn launch(&self, target: &Path) -> Launch {
        let told = self.args.iter().any(|arg| arg.target.is_some());
        Launch {
            program: self.program.clone(),
            args: self.args.iter().map(|arg| arg.with(target)).collect(),
            folder: (!told).then(|| target.to_path_buf()),
        }
    }
}

/// Where a computer keeps its applications.
#[derive(Clone, Debug)]
pub struct AppPlaces {
    pub system: System,
    /// Folders of applications; on Linux, they hold the files that describe them.
    pub folders: Vec<PathBuf>,
    /// Folders of programs: those of `PATH` on Linux, one for each installed application on Windows.
    pub programs: Vec<PathBuf>,
}

impl AppPlaces {
    /// The usual ones, for a user with this home folder and these variables.
    pub fn usual(system: System, home: &Path, variable: impl Fn(&str) -> Option<OsString>) -> Self {
        let variable = |name: &str| variable(name).filter(|value| !value.is_empty());
        let (folders, programs) = match system {
            System::Mac => (mac::folders(home), Vec::new()),
            System::Linux => (linux::folders(home, &variable), linux::programs(&variable)),
            System::Windows => (windows::folders(home, &variable), windows::declared()),
        };
        Self {
            system,
            folders,
            programs,
        }
    }

    /// When the folders changed last: an application comes or goes with a file in them.
    pub fn changed(&self) -> Vec<Option<SystemTime>> {
        let folders = self.folders.iter();
        folders
            .map(|folder| folder.metadata().ok()?.modified().ok())
            .collect()
    }

    /// The applications found there, the one to use first; some have a name for each language.
    pub fn find(&self, kind: AppKind, language: &str) -> Vec<ExternalApp> {
        match self.system {
            System::Mac => mac::find(kind, &self.folders),
            System::Linux => linux::find(kind, self, language),
            System::Windows => windows::find(kind, self),
        }
    }

    /// The application the user picked, if it is one and still there.
    pub fn picked(&self, kind: AppKind, path: &Path) -> Option<ExternalApp> {
        let app = match self.system {
            _ if !path.is_absolute() => None,
            System::Mac => mac::picked(path),
            System::Linux => linux::picked(kind, path),
            System::Windows => windows::picked(kind, path),
        };
        let key = path.to_str()?.to_owned();
        app.map(|app| ExternalApp { key, ..app })
    }
}

/// Starts a program that goes on without Fluxio.
pub fn start(launch: Launch) {
    let mut command = Command::new(launch.program);
    command.args(launch.args);
    if let Some(folder) = launch.folder {
        command.current_dir(folder);
    }
    stand_alone(&mut command);
    // It can stay open for hours: a thread of its own waits for it.
    std::thread::spawn(move || command.status());
}

/// Neither the terminal Fluxio was started from nor its end concern the program.
#[cfg(unix)]
fn stand_alone(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
}

/// A shell gets a window: `CREATE_NEW_CONSOLE`, which changes nothing for the other programs.
#[cfg(windows)]
fn stand_alone(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x10);
}
