//! Windows.

use std::ffi::OsStr;
use std::fs::Metadata;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::programs::{TerminalEnv, own_env};

/// File name of git.
pub const GIT: &str = "git.exe";

/// `CREATE_NO_WINDOW`: a console would flash at each git command.
const NO_WINDOW: u32 = 0x0800_0000;

/// Where git usually is: installed for everyone, for the user, or by Scoop.
pub fn git_places() -> Vec<PathBuf> {
    let places = [
        ("ProgramFiles", r"Git\cmd"),
        ("LOCALAPPDATA", r"Programs\Git\cmd"),
        ("USERPROFILE", r"scoop\shims"),
    ];
    places
        .iter()
        .filter_map(|(base, folder)| {
            let base = std::env::var_os(base).filter(|base| !base.is_empty())?;
            Some(PathBuf::from(base).join(folder).join(GIT))
        })
        .collect()
}

/// Every application gets the user's own search path here.
pub fn terminal_env() -> TerminalEnv {
    own_env()
}

/// Nothing to change, for the same reason.
pub fn with_search_path(command: &[u8], _: &OsStr) -> Vec<u8> {
    command.to_vec()
}

pub fn without_window(command: &mut Command) -> &mut Command {
    command.creation_flags(NO_WINDOW)
}

/// Nothing to prepare: `kill_group` follows the programs started from each other.
pub fn lead_group(_: &mut Command) {}

/// A program without a console cannot be asked to end.
pub fn ask_group_to_end(_: u32) -> bool {
    false
}

pub fn kill_group(leader: u32) {
    let _ = without_window(&mut Command::new("taskkill"))
        .args(["/F", "/T", "/PID", &leader.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Links need a right that most users do not have, so git writes plain files.
pub fn link_support() -> bool {
    false
}

/// Windows has no such mark; git keeps the one of its index.
pub fn is_executable(_: &Metadata) -> bool {
    false
}
