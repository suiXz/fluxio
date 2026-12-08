//! Finds the git programs of this computer, and the search path of the user's terminal.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const VERSION_PREFIX: &str = "git version ";
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// A profile that loads many tools can take a few seconds.
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);
/// Surrounds each value, to find it among what a profile prints.
const MARK: &str = "__fluxio__";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitProgram {
    pub path: PathBuf,
    /// What follows "git version".
    pub version: String,
}

/// What git gets from the user's terminal, and that an application opened from the Dock lacks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalEnv {
    /// Where git and its hooks look for programs.
    pub path: Option<OsString>,
    /// Socket of the SSH agent, when a profile sets its own.
    pub ssh_agent: Option<OsString>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitPrograms {
    /// The terminal's git comes first.
    pub programs: Vec<GitProgram>,
    /// The git that a command typed in the terminal runs.
    pub terminal: Option<PathBuf>,
    pub env: TerminalEnv,
}

/// Looks for git where the terminal does, then in the usual places, then at `picked`.
pub fn find_all(picked: Option<&Path>) -> GitPrograms {
    let places = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
    let mut standard: Vec<PathBuf> = places.map(|place| Path::new(place).join("git")).into();
    standard.push("/usr/bin/git".into());
    find_programs(terminal_env(), picked, &standard)
}

pub fn find_programs(env: TerminalEnv, picked: Option<&Path>, standard: &[PathBuf]) -> GitPrograms {
    let mut seen = HashSet::new();
    let mut check = |path: PathBuf| {
        let file = path.canonicalize().ok()?;
        let program = (!seen.contains(&file)).then(|| check_program(&path))??;
        seen.insert(file);
        Some(program)
    };
    let in_terminal = env.path.as_deref().and_then(|folders| {
        std::env::split_paths(folders).find_map(|folder| check(folder.join("git")))
    });
    let terminal = in_terminal.as_ref().map(|program| program.path.clone());
    let others = standard
        .iter()
        .cloned()
        .chain(picked.map(Path::to_path_buf));
    GitPrograms {
        programs: in_terminal
            .into_iter()
            .chain(others.filter_map(check))
            .collect(),
        terminal,
        env,
    }
}

/// The program at `path`, if it is git.
pub fn check_program(path: &Path) -> Option<GitProgram> {
    if !path.is_file() || !can_run(path) {
        return None;
    }
    let mut command = Command::new(path);
    command.arg("--version");
    let output = output_within(command, VERSION_TIMEOUT)?;
    let version = output.lines().next()?.strip_prefix(VERSION_PREFIX)?;
    Some(GitProgram {
        path: path.to_path_buf(),
        version: version.trim().to_owned(),
    })
}

/// Without Apple's tools, `/usr/bin/git` only opens a window that offers to install them.
fn can_run(path: &Path) -> bool {
    if !cfg!(target_os = "macos") || path != Path::new("/usr/bin/git") {
        return true;
    }
    let mut command = Command::new("/usr/bin/xcode-select");
    command.arg("-p");
    output_within(command, VERSION_TIMEOUT).is_some_and(|folder| !folder.trim().is_empty())
}

fn terminal_env() -> TerminalEnv {
    let own = TerminalEnv {
        path: std::env::var_os("PATH"),
        ssh_agent: std::env::var_os("SSH_AUTH_SOCK"),
    };
    if std::io::stdin().is_terminal() {
        return own;
    }
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| default_shell().into());
    let shell = shell_env(Path::new(&shell), SHELL_TIMEOUT);
    TerminalEnv {
        path: shell.path.or(own.path),
        ssh_agent: shell.ssh_agent.or(own.ssh_agent),
    }
}

fn default_shell() -> &'static str {
    if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    }
}

/// What the profile of `shell` sets.
pub fn shell_env(shell: &Path, timeout: Duration) -> TerminalEnv {
    let mut command = Command::new(shell);
    // `printenv` rather than `$PATH`: some shells write it with spaces.
    let script = format!(
        "echo {MARK}; /usr/bin/printenv PATH; echo {MARK}; /usr/bin/printenv SSH_AUTH_SOCK; echo {MARK}"
    );
    command.args([
        OsStr::new("-l"),
        "-i".as_ref(),
        "-c".as_ref(),
        script.as_ref(),
    ]);
    let output = output_within(command, timeout).unwrap_or_default();
    let value = |index| {
        let value = output.split(MARK).nth(index)?.trim();
        (!value.is_empty()).then(|| value.into())
    };
    TerminalEnv {
        path: value(1),
        ssh_agent: value(2),
    }
}

/// What a command prints, if it ends well and in time.
fn output_within(mut command: Command, timeout: Duration) -> Option<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    // Read apart: a program left behind by the command can keep its output open.
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output);
        let _ = sender.send(output);
    });
    let Ok(output) = receiver.recv_timeout(timeout) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&output).into_owned())
}
