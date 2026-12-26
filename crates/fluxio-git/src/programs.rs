//! Finds the git programs of this computer, and the search path of the user's terminal.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::host;

const VERSION_PREFIX: &str = "git version ";
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// Surrounds each value, to find it among what a profile prints.
const MARK: &str = "__fluxio__";
/// The git that comes with the app, from the folder that holds its program and its resources.
const BUNDLED: &str = "Resources/git/bin/git";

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
    /// Asks the user in place of the terminal; without it, what needs an answer fails.
    pub asker: Option<AskProgram>,
    /// Git speaks English, for Fluxio to read what it says of a server.
    pub english: bool,
    /// Git asks for a login even when its helpers have one.
    pub without_helpers: bool,
}

/// The program that git and SSH start to ask something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskProgram {
    pub path: PathBuf,
    /// How it reaches the action that waits for the answer.
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitPrograms {
    /// The terminal's git comes first.
    pub programs: Vec<GitProgram>,
    /// The git that a command typed in the terminal runs.
    pub terminal: Option<PathBuf>,
    pub env: TerminalEnv,
}

/// Looks for git where the terminal does, then in the usual places, then at `picked`; the one that
/// comes with the app is last.
pub fn find_all(picked: Option<&Path>) -> GitPrograms {
    let app = std::env::current_exe().ok();
    let bundled = app.and_then(|app| bundled_git(&app));
    // Kept locked meanwhile: a reading that needs it waits rather than asking too.
    let env = lock_terminal().insert(host::terminal_env()).clone();
    find_programs(env, picked, &host::git_places(), bundled.as_deref())
}

/// The last answer of the terminal, asked the first time only: a profile can take seconds.
pub(crate) fn terminal_env() -> TerminalEnv {
    lock_terminal()
        .get_or_insert_with(host::terminal_env)
        .clone()
}

fn lock_terminal() -> MutexGuard<'static, Option<TerminalEnv>> {
    static TERMINAL: Mutex<Option<TerminalEnv>> = Mutex::new(None);
    TERMINAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The git that comes with the app started from `program`.
pub fn bundled_git(program: &Path) -> Option<PathBuf> {
    let git = program.parent()?.parent()?.join(BUNDLED);
    git.is_file().then_some(git)
}

/// Whether this git came with the app, wherever the app is or was.
pub fn is_bundled(git: &Path) -> bool {
    git.ends_with(BUNDLED)
}

/// What a git that was not installed must be told: where the rest of it is.
pub(crate) fn bundled_env(git: &Path) -> Option<[(&'static str, PathBuf); 2]> {
    let folder = is_bundled(git).then(|| git.parent()?.parent())??;
    Some([
        ("GIT_EXEC_PATH", folder.join("libexec/git-core")),
        ("GIT_TEMPLATE_DIR", folder.join("share/git-core/templates")),
    ])
}

pub fn find_programs(
    env: TerminalEnv,
    picked: Option<&Path>,
    standard: &[PathBuf],
    bundled: Option<&Path>,
) -> GitPrograms {
    let mut seen = HashSet::new();
    let mut check = |path: PathBuf| {
        let file = host::canonical(&path).ok()?;
        let program = (!seen.contains(&file)).then(|| check_program(&path))??;
        seen.insert(file);
        Some(program)
    };
    let in_terminal = env.path.as_deref().and_then(|folders| {
        std::env::split_paths(folders).find_map(|folder| check(folder.join(host::GIT)))
    });
    let terminal = in_terminal.as_ref().map(|program| program.path.clone());
    let others = standard
        .iter()
        .cloned()
        // The app may have moved since its git was picked.
        .chain(picked.filter(|git| !is_bundled(git)).map(Path::to_path_buf))
        .chain(bundled.map(Path::to_path_buf));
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
    let line = first_line(command)?;
    let version = line.strip_prefix(VERSION_PREFIX)?;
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
    first_line(command).is_some_and(|folder| !folder.trim().is_empty())
}

/// What this program was given.
pub(crate) fn own_env() -> TerminalEnv {
    TerminalEnv {
        path: std::env::var_os("PATH"),
        ssh_agent: std::env::var_os("SSH_AUTH_SOCK"),
        ..Default::default()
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
    let mut marks = 0;
    // Not until the end of the output: a program the profile starts can keep it open.
    let output = output_until(command, timeout, |line| {
        marks += line.matches(MARK).count();
        marks >= 3
    })
    .unwrap_or_default();
    let value = |index| {
        let value = output.split(MARK).nth(index)?.trim();
        (!value.is_empty()).then(|| value.into())
    };
    TerminalEnv {
        path: value(1),
        ssh_agent: value(2),
        ..Default::default()
    }
}

fn first_line(command: Command) -> Option<String> {
    output_until(command, VERSION_TIMEOUT, |_| true)
}

/// What a command prints up to the line that `is_last` recognizes, if that one comes in time.
fn output_until(
    mut command: Command,
    timeout: Duration,
    mut is_last: impl FnMut(&str) -> bool,
) -> Option<String> {
    let mut child = host::without_window(&mut command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = BufReader::new(child.stdout.take()?);
    let (sender, receiver) = mpsc::channel();
    // Read to its end in any case: a program left behind by the command may still write there.
    std::thread::spawn(move || {
        for line in stdout.split(b'\n').map_while(Result::ok) {
            let _ = sender.send(String::from_utf8_lossy(&line).into_owned());
        }
    });
    let deadline = Instant::now() + timeout;
    let mut output = String::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(line) = receiver.recv_timeout(left) else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        output.push_str(&line);
        output.push('\n');
        if is_last(&line) {
            break;
        }
    }
    // Its end delays nobody: a profile may have a logout script.
    std::thread::spawn(move || child.wait());
    Some(output)
}
