use std::ffi::OsString;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

/// The program a terminal starts, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    /// The program and its arguments; none is the shell of the user.
    pub command: Vec<OsString>,
    pub folder: PathBuf,
    /// Added to the environment of Fluxio.
    pub env: Vec<(OsString, OsString)>,
    /// The language to speak where nothing says it, like `fr_FR.UTF-8`: an app started from the
    /// Dock has none, and accents would come out wrong.
    pub language: String,
}

impl Shell {
    /// The shell of the user.
    pub fn of_user(folder: &Path, language: &str) -> Self {
        Self {
            command: Vec::new(),
            folder: folder.to_owned(),
            env: Vec::new(),
            language: language.to_owned(),
        }
    }

    /// The name on its tab, like `zsh`.
    pub fn name(&self) -> String {
        let program = match self.command.first() {
            Some(program) => PathBuf::from(program),
            None => user_shell(),
        };
        let name = program.file_stem().unwrap_or(program.as_os_str());
        name.to_string_lossy().into_owned()
    }

    pub(crate) fn builder(&self) -> CommandBuilder {
        let mut builder = match self.command.split_first() {
            Some((program, args)) => {
                let mut builder = CommandBuilder::new(program);
                builder.args(args);
                builder
            }
            // A terminal of a Mac opens a login shell: it reads the PATH of the user there.
            None if cfg!(target_os = "macos") => CommandBuilder::new_default_prog(),
            None => CommandBuilder::new(user_shell()),
        };
        builder.cwd(&self.folder);
        builder.env("TERM", "xterm-256color");
        builder.env("COLORTERM", "truecolor");
        builder.env("TERM_PROGRAM", "Fluxio");
        builder.env_remove("TERM_PROGRAM_VERSION");
        let said = |name| builder.get_env(name).is_some_and(|value| !value.is_empty());
        if cfg!(unix) && !["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(said) {
            builder.env("LANG", &self.language);
        }
        for (name, value) in &self.env {
            builder.env(name, value);
        }
        builder
    }
}

/// `$SHELL`, or the one of the account.
#[cfg(unix)]
fn user_shell() -> PathBuf {
    CommandBuilder::new_default_prog().get_shell().into()
}

/// PowerShell, the recent one first.
#[cfg(windows)]
fn user_shell() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    ["pwsh.exe", "powershell.exe"]
        .into_iter()
        .find_map(|name| {
            let mut places = std::env::split_paths(&path).map(|folder| folder.join(name));
            places.find(|place| place.is_file())
        })
        .unwrap_or_else(|| CommandBuilder::new_default_prog().get_shell().into())
}
