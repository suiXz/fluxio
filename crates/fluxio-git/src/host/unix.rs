//! macOS and Linux.

use std::ffi::OsStr;
use std::fs::Metadata;
use std::io::IsTerminal;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::programs::{TerminalEnv, own_env, shell_env};

/// File name of git.
pub const GIT: &str = "git";
/// File name of Git LFS.
pub const GIT_LFS: &str = "git-lfs";

/// A profile that loads many tools can take a few seconds.
const SHELL_TIMEOUT: Duration = Duration::from_secs(10);

pub use notify_debouncer_mini::notify::RecommendedWatcher as SystemWatcher;

/// How many folders may be watched; `None` where one watch covers everything below a folder.
pub fn watch_limit() -> Option<usize> {
    if cfg!(target_os = "macos") {
        return None;
    }
    // A quarter of what all the programs of the user share; 8192 on an old Linux.
    let shared = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches");
    let shared = shared.ok().and_then(|count| count.trim().parse().ok());
    Some(shared.unwrap_or(8192) / 4)
}

/// Where git usually is.
pub fn git_places() -> Vec<PathBuf> {
    let folders = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/local/bin",
        "/usr/bin",
    ];
    folders
        .iter()
        .map(|folder| Path::new(folder).join(GIT))
        .collect()
}

/// An application opened from the Dock or a menu lacks what the user's profile sets.
pub fn terminal_env() -> TerminalEnv {
    let own = own_env();
    if std::io::stdin().is_terminal() {
        return own;
    }
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| default_shell().into());
    let shell = shell_env(Path::new(&shell), SHELL_TIMEOUT);
    TerminalEnv {
        path: shell.path.or(own.path),
        ssh_agent: shell.ssh_agent.or(own.ssh_agent),
        ..own
    }
}

/// The shell command that runs `command` where programs are looked for in `path`.
pub fn with_search_path(command: &[u8], path: &OsStr) -> Vec<u8> {
    let mut script = b"PATH='".to_vec();
    for &byte in path.as_bytes() {
        match byte {
            b'\'' => script.extend(br"'\''"),
            // Kept apart from what follows: `%f` is the name of the file in a filter.
            b'%' => script.extend(b"%''"),
            _ => script.push(byte),
        }
    }
    script.extend(b"'; export PATH; ");
    script.extend(command);
    script
}

fn default_shell() -> &'static str {
    if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    }
}

/// A number for the program that started this one, and for no other.
pub fn caller() -> Option<u64> {
    Some(std::os::unix::process::parent_id().into())
}

/// Programs never open a window of their own here.
pub fn without_window(command: &mut Command) -> &mut Command {
    command
}

/// Puts the command in a group of its own: the programs it starts can be stopped with it.
pub fn lead_group(command: &mut Command) {
    command.process_group(0);
}

/// Asks a group to end; `false` when that cannot be asked here.
pub fn ask_group_to_end(leader: u32) -> bool {
    signal_group(leader, "TERM");
    true
}

pub fn kill_group(leader: u32) {
    signal_group(leader, "KILL");
}

/// The standard library only knows how to kill one process.
fn signal_group(group: u32, signal: &str) {
    let _ = Command::new("/bin/sh")
        .args(["-c", "kill -s \"$1\" -- \"-$2\"", "sh", signal])
        .arg(group.to_string())
        .stderr(Stdio::null())
        .status();
}

/// Whether git writes links in the work tree when the settings say nothing.
pub fn link_support() -> bool {
    true
}

pub fn is_executable(metadata: &Metadata) -> bool {
    metadata.permissions().mode() & 0o100 != 0
}

/// Whether git runs a hook, from what the disk says of it.
pub fn may_run(hook: &Metadata) -> bool {
    hook.permissions().mode() & 0o111 != 0
}

pub fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub fn set_executable(file: &Path, on: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut rights = std::fs::metadata(file)?.permissions();
    let mode = rights.mode();
    // Whoever reads it runs it, as git does.
    let mode = if on {
        mode | (mode & 0o444) >> 2
    } else {
        mode & !0o111
    };
    rights.set_mode(mode);
    std::fs::set_permissions(file, rights)
}

/// Makes a folder that only the user can open, as SSH wants the one of its keys.
pub fn make_private_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700).create(path)
}
