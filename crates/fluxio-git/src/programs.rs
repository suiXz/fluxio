//! Finds the git programs of this computer, and the search path of the user's terminal.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::hook_run::HookWatch;
use crate::journal::Journal;
use crate::large_files::LeftOuts;
use crate::{host, process};

const VERSION_PREFIX: &str = "git version ";
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// Surrounds each value, to find it among what a profile prints.
const MARK: &str = "__fluxio__";
/// The git that comes with the app, from the folder that holds its program and its resources.
const BUNDLED: &str = "Resources/git/bin/git";
/// The folder of the Git LFS that comes with it.
const BUNDLED_LFS: &str = "Resources/git/lfs";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitProgram {
    pub path: PathBuf,
    /// What follows "git version".
    pub version: String,
}

impl GitProgram {
    /// Whether it is at least of this version.
    pub fn is_since(&self, major: u32, minor: u32) -> bool {
        let mut parts = self
            .version
            .split('.')
            .map(|part| part.parse().unwrap_or(0));
        let mut next = || parts.next().unwrap_or(0);
        (next(), next()) >= (major, minor)
    }
}

/// The Git LFS that git runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLfs {
    pub version: String,
    pub is_bundled: bool,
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
    /// No program opens a window of its own to ask something.
    pub quiet: bool,
    /// Git speaks English, for Fluxio to read what it says of a server.
    pub english: bool,
    /// Git asks for a login even when its helpers have one.
    pub without_helpers: bool,
    /// Commits and tags are not signed, whatever the settings of git say.
    pub unsigned: bool,
    /// The hooks that may refuse an action are passed over.
    pub without_hooks: bool,
    pub lfs: Lfs,
    /// Where Git LFS writes how far it is.
    pub lfs_progress: Option<PathBuf>,
    /// Git goes on without the large files it cannot get, and names them here.
    pub left_out: Option<LeftOuts>,
    /// A fetch takes away the remote branches that are gone from the server.
    pub prunes: bool,
    /// Follows the hooks that git runs.
    pub hooks: Option<HookWatch>,
    /// Keeps the commands that act.
    pub journal: Option<Journal>,
}

/// Whether git can use Git LFS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lfs {
    #[default]
    Missing,
    /// The program is there, but the settings of git do not name it.
    NotSetUp,
    Ready,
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
    pub lfs: Option<GitLfs>,
}

/// Looks for git where the terminal does, then in the usual places, then at `picked`; the one that
/// comes with the app is last.
pub fn find_all(picked: Option<&Path>) -> GitPrograms {
    // Kept locked meanwhile: a reading that needs it waits rather than asking too.
    let mut terminal = lock_terminal();
    let found = search(picked);
    *terminal = Some(found.env.clone());
    found
}

fn search(picked: Option<&Path>) -> GitPrograms {
    let app = std::env::current_exe().ok();
    let bundled = app.and_then(|app| bundled_git(&app));
    let env = host::terminal_env();
    find_programs(env, picked, &host::git_places(), bundled.as_deref())
}

/// The last answer of the terminal, asked the first time only: a profile can take seconds.
pub(crate) fn terminal_env() -> TerminalEnv {
    lock_terminal()
        .get_or_insert_with(|| search(None).env)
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
    let programs: Vec<_> = in_terminal
        .into_iter()
        .chain(others.filter_map(check))
        .collect();
    let path = env.path.map(|path| complete(path, &programs, bundled));
    let mut env = TerminalEnv { path, ..env };
    let lfs = look_for_lfs(&env);
    if let (Some(git), Some(_)) = (programs.first(), &lfs) {
        env.lfs = lfs_settings(&git.path, &env);
    }
    GitPrograms {
        programs,
        terminal,
        env,
        lfs,
    }
}

/// Adds to a search path what the app comes with, for what is not installed.
fn complete(path: OsString, programs: &[GitProgram], bundled: Option<&Path>) -> OsString {
    let Some((git, all)) = bundled.and_then(|git| Some((git.parent()?, git.parent()?.parent()?)))
    else {
        return path;
    };
    // First: without a git, macOS has a program of that name that only offers to install one.
    let own = programs.first().filter(|git| is_bundled(&git.path));
    let folders = own.map(|_| git.to_path_buf()).into_iter();
    let folders = folders.chain(std::env::split_paths(&path));
    // Last: the Git LFS of the user is the one that runs.
    let folders = folders.chain([all.join("lfs")]);
    std::env::join_paths(folders).unwrap_or(path)
}

fn look_for_lfs(env: &TerminalEnv) -> Option<GitLfs> {
    let mut files = std::env::split_paths(env.path.as_deref()?).map(|at| at.join(host::GIT_LFS));
    let program = files.find(|file| file.is_file())?;
    let mut command = Command::new(&program);
    command.arg("version");
    // `git-lfs/3.8.1 (GitHub; darwin arm64; go 1.27.3)`
    let line = first_line(command).unwrap_or_default();
    let version = line.strip_prefix("git-lfs/").unwrap_or_default();
    Some(GitLfs {
        version: version.split(' ').next().unwrap_or_default().to_owned(),
        is_bundled: program.parent().is_some_and(|at| at.ends_with(BUNDLED_LFS)),
    })
}

/// Whether the settings of git name Git LFS.
fn lfs_settings(git: &Path, env: &TerminalEnv) -> Lfs {
    let mut command = process::git(git, env, Path::new("/"));
    command.args(["config", "--get", "filter.lfs.process"]);
    match first_line(command).is_some_and(|line| !line.is_empty()) {
        true => Lfs::Ready,
        false => Lfs::NotSetUp,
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
