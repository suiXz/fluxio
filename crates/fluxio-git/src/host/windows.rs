//! Windows.

use std::ffi::OsStr;
use std::fs::Metadata;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use notify_debouncer_mini::notify::event::{EventKind, ModifyKind};
use notify_debouncer_mini::notify::{
    Config, Event, EventHandler, RecommendedWatcher, RecursiveMode, Result, Watcher, WatcherKind,
};
use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::programs::{TerminalEnv, own_env};
use crate::watched_folders::is_folder;

/// File name of git.
pub const GIT: &str = "git.exe";
/// File name of Git LFS.
pub const GIT_LFS: &str = "git-lfs.exe";

/// `CREATE_NO_WINDOW`: a console would flash at each git command.
const NO_WINDOW: u32 = 0x0800_0000;

/// SSH makes one or two.
const MAX_COPIES: usize = 8;

/// One watch covers everything below a folder: no need to count them.
pub fn watch_limit() -> Option<usize> {
    None
}

/// The watcher of the system, without the news of the folders themselves.
///
/// Windows reports a folder when it is only listed; what changes in it is reported for itself.
pub struct SystemWatcher(RecommendedWatcher);

impl Watcher for SystemWatcher {
    fn new<F: EventHandler>(mut handler: F, config: Config) -> Result<Self> {
        let handler = move |event: Result<Event>| {
            if !event.as_ref().is_ok_and(is_about_a_folder) {
                handler.handle_event(event);
            }
        };
        RecommendedWatcher::new(handler, config).map(Self)
    }

    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> Result<()> {
        self.0.watch(path, mode)
    }

    fn unwatch(&mut self, path: &Path) -> Result<()> {
        self.0.unwatch(path)
    }

    fn kind() -> WatcherKind {
        RecommendedWatcher::kind()
    }
}

/// Whether a folder that stays where it is changed, rather than what it holds.
fn is_about_a_folder(event: &Event) -> bool {
    let is_change = event.kind == EventKind::Modify(ModifyKind::Any);
    is_change && event.paths.iter().all(|path| is_folder(path))
}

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

/// A number for the program that started this one, and for no other.
///
/// SSH starts others from a copy of itself, a new one each time: the first of them is the one.
pub fn caller() -> Option<u64> {
    let mut system = System::new().ok()?;
    let nothing_more = ProcessRefreshKind::nothing();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, nothing_more);
    let parent = |of: &Process| system.process(of.parent()?);
    let caller = parent(system.process(Pid::from_u32(std::process::id()))?)?;
    let same_name = |of: &&Process| parent(of).filter(|above| above.name() == caller.name());
    let copies = std::iter::successors(Some(caller), same_name).take(MAX_COPIES);
    let first = copies.last()?;
    // Windows soon gives the number of a program that ended to another.
    Some(first.start_time() << 32 | u64::from(first.pid().as_u32()))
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

/// Git runs any hook here.
pub fn may_run(_: &Metadata) -> bool {
    true
}

/// There was a link already: the user has the right to make some.
pub fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

pub fn set_executable(_: &Path, _: bool) -> std::io::Result<()> {
    Ok(())
}

/// Makes a folder; the one of the user is closed to the others already.
pub fn make_private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}
