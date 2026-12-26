//! Follows the hooks that git runs: their names, what they write, how they end, and stops them.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, Signal, System};

use crate::host;
use crate::process::{Piece, without_colors};

/// Names the file where git tells what it starts.
const VARIABLE: &str = "GIT_TRACE2_EVENT";
const SHORT: &str = "GIT_TRACE2_EVENT_BRIEF";
const READ_EVERY: Duration = Duration::from_millis(50);
/// A hook that takes less is not told of.
const SLOW: Duration = Duration::from_secs(1);
/// What a hook gets to end by itself before it is forced to.
const CLEAN_UP: Duration = Duration::from_secs(3);
/// Lines shown of a hook that runs.
const LAST_LINES: usize = 3;
/// The most that is kept of what the hooks write.
const KEPT: usize = 256 * 1024;
/// What a shell says of a program it does not find.
const NOT_FOUND: i32 = 127;
/// A server runs these: git does, when the server is a folder of this computer.
const OF_SERVERS: [&str; 6] = [
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "push-to-checkout",
];

/// A hook that has been running for a while.
#[derive(Clone, Debug)]
pub struct RunningHook {
    pub name: String,
    pub seconds: u64,
    /// The last lines it wrote.
    pub lines: Vec<String>,
    stop: Arc<AtomicBool>,
}

impl RunningHook {
    /// Stops it and what it started, then those that the same action would run. Git ends cleanly.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A hook that did not end well.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedHook {
    /// As git names it: `pre-commit`.
    pub name: String,
    pub file: PathBuf,
    pub code: i32,
    pub why: HookTrouble,
    /// What it wrote.
    pub said: String,
}

/// Why a hook did not end well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookTrouble {
    /// It said no.
    Refused,
    /// The user stopped it.
    Stopped,
    /// It calls a program that is not there.
    MissingProgram,
    /// Its first line names a program that is not there.
    BadFirstLine,
    /// Its lines end as on Windows.
    WindowsLines,
    /// It wants to ask something in a terminal.
    NeedsTerminal,
}

impl FailedHook {
    /// Whether it runs once the work is done, and cannot refuse it.
    pub fn is_after(&self) -> bool {
        self.name.starts_with("post-")
    }
}

/// How a hook ended, well or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookRun {
    pub name: String,
    pub lasted: Duration,
    pub ended: SystemTime,
    /// Nothing when it ended well.
    pub why: Option<HookTrouble>,
}

type Tell = Box<dyn Fn(Option<RunningHook>) + Send>;

/// Follows the hooks of an action, shared by the copies of an environment.
#[derive(Clone)]
pub struct HookWatch(Arc<Shared>);

struct Shared {
    stop: Arc<AtomicBool>,
    tell: Mutex<Tell>,
    failed: Mutex<Vec<FailedHook>>,
    runs: Mutex<Vec<HookRun>>,
}

impl HookWatch {
    /// `tell` hears of a slow hook again and again, then nothing once it has ended.
    pub(crate) fn new(tell: impl Fn(Option<RunningHook>) + Send + 'static) -> Self {
        Self(Arc::new(Shared {
            stop: Arc::default(),
            tell: Mutex::new(Box::new(tell)),
            failed: Mutex::default(),
            runs: Mutex::default(),
        }))
    }

    /// Whether the user stopped a hook: those of the same action are stopped too.
    pub(crate) fn is_stopped(&self) -> bool {
        self.0.stop.load(Ordering::Relaxed)
    }

    /// The hook that made git give up, once git has failed.
    pub(crate) fn refusal(&self) -> Option<FailedHook> {
        let failed = lock(&self.0.failed);
        let refusal = failed.iter().rev().find(|hook| !hook.is_after());
        refusal.or(failed.last()).cloned()
    }

    /// The hook that failed once the work was done, which git does not tell.
    pub(crate) fn late_failure(&self) -> Option<FailedHook> {
        let failed = lock(&self.0.failed);
        failed.iter().rfind(|hook| hook.is_after()).cloned()
    }

    /// Every hook that ran, in order.
    pub(crate) fn runs(&self) -> Vec<HookRun> {
        std::mem::take(&mut lock(&self.0.runs))
    }

    fn tell(&self, hook: Option<RunningHook>) {
        lock(&self.0.tell)(hook);
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl std::fmt::Debug for HookWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HookWatch").field(&self.0.failed).finish()
    }
}

impl PartialEq for HookWatch {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for HookWatch {}

/// Runs `git`, which starts `command` and gives it the flag that kills it, and follows its hooks.
/// Once `cancelled`, the hook under way is stopped first: killed alone, git would leave it behind.
pub(crate) fn followed<T>(
    command: &mut Command,
    watch: &HookWatch,
    cancelled: &AtomicBool,
    git: impl FnOnce(&mut Command, &AtomicBool, &dyn Fn(&Piece)) -> T,
) -> T {
    let Some(folder) = private_folder() else {
        return git(command, cancelled, &|_| {});
    };
    let file = folder.join("events");
    // Without the short form, git gives the time.
    command.env(VARIABLE, &file).env_remove(SHORT);
    let written = Mutex::new(Written::default());
    let kill = AtomicBool::new(false);
    let (end, ended) = mpsc::channel::<()>();
    let (result, ended) = std::thread::scope(|scope| {
        let following = scope.spawn(|| {
            let ended = ended;
            let mut follower = Follower {
                watch,
                written: &written,
                events: None,
                begun: Vec::new(),
                hooks: Hooks::default(),
                ended: Vec::new(),
                told: None,
                asked_to_stop: None,
            };
            while ended.recv_timeout(READ_EVERY) == Err(RecvTimeoutError::Timeout) {
                let cancelled = cancelled.load(Ordering::Relaxed);
                follower.read(&file, cancelled);
                if cancelled && !follower.hooks.is_running() {
                    kill.store(true, Ordering::Relaxed);
                }
                follower.tell_and_stop(cancelled);
            }
            follower.read(&file, cancelled.load(Ordering::Relaxed));
            follower.close();
            follower.ended
        });
        let result = git(command, &kill, &|piece| lock(&written).add(piece));
        drop(end);
        (result, following.join().unwrap_or_default())
    });
    let written = written.into_inner().unwrap_or_else(PoisonError::into_inner);
    let root = command.get_current_dir().unwrap_or(Path::new(""));
    let mut failed = Vec::new();
    for (end, is_stopped, at) in ended {
        let file = root.join(&end.file);
        let mut run = HookRun {
            name: end.name.clone(),
            lasted: end.lasted,
            ended: at,
            why: None,
        };
        if end.code != 0 {
            let said = written.between(end.began, end.ended);
            let why = match is_stopped {
                true => HookTrouble::Stopped,
                false => why(&file, end.code, &said),
            };
            run.why = Some(why);
            failed.push(FailedHook {
                why,
                name: end.name,
                file,
                code: end.code,
                said,
            });
        }
        lock(&watch.0.runs).push(run);
    }
    // What ends with a cancelled action has not failed.
    if !cancelled.load(Ordering::Relaxed) {
        lock(&watch.0.failed).extend(failed);
    }
    let _ = std::fs::remove_dir_all(folder);
    result
}

/// Git may write there the address of a server with its password.
pub(crate) fn private_folder() -> Option<PathBuf> {
    let mut name = [0; 16];
    getrandom::fill(&mut name).ok()?;
    let name = format!("fluxio-hooks-{:032x}", u128::from_ne_bytes(name));
    let folder = std::env::temp_dir().join(name);
    host::make_private_folder(&folder).ok()?;
    Some(folder)
}

struct Follower<'a> {
    watch: &'a HookWatch,
    /// The last of what git and its hooks wrote.
    written: &'a Mutex<Written>,
    events: Option<BufReader<std::fs::File>>,
    /// The start of a line that git is writing.
    begun: Vec<u8>,
    hooks: Hooks,
    /// Those that ended, whether the user had stopped them, and when.
    ended: Vec<(HookEnd, bool, SystemTime)>,
    /// The seconds last told of.
    told: Option<u64>,
    asked_to_stop: Option<Instant>,
}

impl Follower<'_> {
    fn read(&mut self, file: &Path, cancelled: bool) {
        if self.events.is_none() {
            self.events = std::fs::File::open(file).ok().map(BufReader::new);
        }
        let Some(events) = &mut self.events else {
            return;
        };
        while events
            .read_until(b'\n', &mut self.begun)
            .is_ok_and(|read| read > 0)
        {
            if self.begun.last() != Some(&b'\n') {
                break;
            }
            let event = serde_json::from_slice(&self.begun);
            self.begun.clear();
            let Ok(event) = event else { continue };
            if let Some(end) = self.hooks.hear(&event) {
                let is_stopped = cancelled || self.watch.is_stopped();
                self.ended.push((end, is_stopped, SystemTime::now()));
            }
        }
    }

    fn tell_and_stop(&mut self, cancelled: bool) {
        let Some(hook) = &self.hooks.running else {
            return self.close();
        };
        if cancelled || self.watch.is_stopped() {
            let since = *self.asked_to_stop.get_or_insert_with(Instant::now);
            stop_below(hook.git, since.elapsed() >= CLEAN_UP);
        }
        let elapsed = hook.since.elapsed();
        if elapsed < SLOW || self.told == Some(elapsed.as_secs()) {
            return;
        }
        self.told = Some(elapsed.as_secs());
        let hook = RunningHook {
            name: hook.name.clone(),
            seconds: elapsed.as_secs(),
            lines: last_lines(&lock(self.written).between(hook.began, None)),
            stop: self.watch.0.stop.clone(),
        };
        self.watch.tell(Some(hook));
    }

    /// No hook runs any more.
    fn close(&mut self) {
        self.asked_to_stop = None;
        if self.told.take().is_some() {
            self.watch.tell(None);
        }
    }
}

/// The errors of git and of its hooks, as they came.
#[derive(Default)]
struct Written {
    pieces: Vec<(Moment, Vec<u8>)>,
    size: usize,
}

impl Written {
    fn add(&mut self, piece: &Piece) {
        self.size += piece.text.len();
        self.pieces.push((Moment::of(piece.at), piece.text.clone()));
        while self.size > KEPT && self.pieces.len() > 1 {
            self.size -= self.pieces.remove(0).1.len();
        }
    }

    /// What was written from a moment on, or from the start, until another one.
    fn between(&self, from: Option<Moment>, to: Option<Moment>) -> String {
        let is_in = |at: &Moment| {
            from.is_none_or(|from| at.is_since(from))
                && to.is_none_or(|to| Moment(to.0 + LATE).is_since(*at))
        };
        let pieces = self.pieces.iter().filter(|(at, _)| is_in(at));
        let said: Vec<u8> = pieces.flat_map(|(_, text)| text).copied().collect();
        let said = without_colors(&String::from_utf8_lossy(&said));
        said.trim_end().to_owned()
    }
}

/// Microseconds since midnight, which both git and Fluxio can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Moment(u64);

const DAY: u64 = 24 * 3600 * 1_000_000;
/// The last words of a hook may be read after its end.
const LATE: u64 = 100_000;

impl Moment {
    fn of(time: SystemTime) -> Self {
        let since = time.duration_since(SystemTime::UNIX_EPOCH);
        let micros = since.map_or(0, |since| since.as_micros() % u128::from(DAY));
        Self(micros.try_into().unwrap_or_default())
    }

    /// Reads `2026-12-25T22:17:33.033881Z`.
    fn parse(time: &str) -> Option<Self> {
        let (_, time) = time.strip_suffix('Z')?.split_once('T')?;
        let (time, micros) = time.split_once('.')?;
        let mut seconds = 0;
        for part in time.split(':') {
            seconds = seconds * 60 + part.parse::<u64>().ok()?;
        }
        Some(Self(seconds * 1_000_000 + micros.parse::<u64>().ok()?))
    }

    /// Midnight may have passed between the two.
    fn since(self, other: Self) -> u64 {
        (self.0 + 2 * DAY - other.0) % DAY
    }

    fn is_since(self, other: Self) -> bool {
        self.since(other) < DAY / 2
    }
}

fn last_lines(said: &str) -> Vec<String> {
    let lines: Vec<_> = said
        .lines()
        .map(|line| line.rsplit('\r').next().unwrap_or(line).trim_end())
        .filter(|line| !line.is_empty())
        .collect();
    let first = lines.len().saturating_sub(LAST_LINES);
    lines[first..].iter().map(|&line| line.to_owned()).collect()
}

/// Why a hook ended with `code`, from its script and what it said.
fn why(file: &Path, code: i32, said: &str) -> HookTrouble {
    let first_line = || {
        let mut line = Vec::new();
        let file = std::fs::File::open(file).ok()?;
        BufReader::new(file).read_until(b'\n', &mut line).ok()?;
        Some(line)
    };
    let never_began = code == -1;
    if never_began || code == NOT_FOUND {
        let first = first_line().unwrap_or_default();
        if first.starts_with(b"#!") && first.ends_with(b"\r\n") {
            return HookTrouble::WindowsLines;
        }
        return match never_began {
            true => HookTrouble::BadFirstLine,
            false => HookTrouble::MissingProgram,
        };
    }
    match said.contains("/dev/tty") {
        true => HookTrouble::NeedsTerminal,
        false => HookTrouble::Refused,
    }
}

/// The hooks of one action, as git tells of them. Those that a hook starts itself are left out.
#[derive(Default)]
struct Hooks {
    running: Option<Running>,
}

struct Running {
    /// The git that waits for it, then its number for that git.
    session: String,
    child: u64,
    git: Pid,
    name: String,
    file: PathBuf,
    since: Instant,
    began: Option<Moment>,
}

impl Running {
    fn lasted(&self, ended: Option<Moment>) -> Duration {
        let micros = self
            .began
            .zip(ended)
            .map(|(began, ended)| ended.since(began));
        micros.map_or_else(|| self.since.elapsed(), Duration::from_micros)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct HookEnd {
    name: String,
    file: PathBuf,
    code: i32,
    lasted: Duration,
    began: Option<Moment>,
    ended: Option<Moment>,
}

impl Hooks {
    fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The hook that has just ended, if one has.
    fn hear(&mut self, event: &serde_json::Value) -> Option<HookEnd> {
        let session = event["sid"].as_str()?;
        let child = event["child_id"].as_u64()?;
        let at = event["time"].as_str().and_then(Moment::parse);
        match (event["event"].as_str()?, &self.running) {
            ("child_start", None) if event["child_class"] == "hook" => {
                let name = event["hook_name"].as_str()?;
                if OF_SERVERS.contains(&name) {
                    return None;
                }
                self.running = Some(Running {
                    session: session.to_owned(),
                    child,
                    git: process_of(session)?,
                    name: name.to_owned(),
                    file: event["argv"][0].as_str().unwrap_or(name).into(),
                    since: Instant::now(),
                    began: at,
                });
                None
            }
            ("child_exit", Some(hook)) if hook.session == session && hook.child == child => {
                let code = event["code"].as_i64().and_then(|code| code.try_into().ok());
                let hook = self.running.take()?;
                Some(HookEnd {
                    lasted: hook.lasted(at),
                    name: hook.name,
                    file: hook.file,
                    code: code.unwrap_or(-1),
                    began: hook.began,
                    ended: at,
                })
            }
            _ => None,
        }
    }
}

/// The process of a git, from the name it gives itself: `…/20261225T221733.033881Z-H0a7c9cdf-P00007353`.
fn process_of(session: &str) -> Option<Pid> {
    let (_, number) = session.rsplit_once("-P")?;
    u32::from_str_radix(number, 16).ok().map(Pid::from_u32)
}

/// Stops everything that a git has started, but not git itself.
fn stop_below(git: Pid, by_force: bool) {
    let Ok(mut system) = System::new() else {
        return;
    };
    let nothing_more = ProcessRefreshKind::nothing();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, nothing_more);
    let mut children: HashMap<Pid, Vec<&Process>> = HashMap::new();
    for process in system.processes().values() {
        if let Some(parent) = process.parent() {
            children.entry(parent).or_default().push(process);
        }
    }
    let started_at = |pid| system.process(pid).map(Process::start_time);
    let mut below = Vec::new();
    let mut parents = vec![git];
    while let Some(parent) = parents.pop() {
        for child in children.remove(&parent).unwrap_or_default() {
            // The number of a program that ended may have gone to another one.
            if started_at(parent) <= Some(child.start_time()) {
                parents.push(child.pid());
                below.push(child);
            }
        }
    }
    for process in below {
        if by_force || process.kill_with(Signal::Term).is_none() {
            process.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> serde_json::Value {
        serde_json::from_str(text).unwrap()
    }

    fn start(session: &str, child: u32, name: &str) -> serde_json::Value {
        event(&format!(
            r#"{{"event":"child_start","sid":"{session}","child_id":{child},"child_class":"hook","hook_name":"{name}","argv":[".git/hooks/{name}"]}}"#
        ))
    }

    fn exit(session: &str, child: u32, code: i32) -> serde_json::Value {
        event(&format!(
            r#"{{"event":"child_exit","sid":"{session}","child_id":{child},"code":{code}}}"#
        ))
    }

    #[test]
    fn a_hook_is_followed_from_its_start_to_its_end() {
        let mut hooks = Hooks::default();
        assert_eq!(hooks.hear(&event(r#"{"event":"start","sid":"a"}"#)), None);
        let git = "20261225T221733Z-H0a7c9cdf-P00007353";
        let merge = format!("{git}/20261225T221734Z-H0a7c9cdf-P0000ab12");
        // A pull starts another git, whose hooks are the ones of the pull.
        hooks.hear(&start(&merge, 2, "pre-merge-commit"));
        let running = hooks.running.as_ref().unwrap();
        assert_eq!(running.git, Pid::from_u32(0xab12));
        assert_eq!(hooks.hear(&exit(git, 2, 0)), None);
        assert_eq!(hooks.hear(&exit(&merge, 1, 0)), None);
        let end = HookEnd {
            name: "pre-merge-commit".into(),
            file: ".git/hooks/pre-merge-commit".into(),
            code: 3,
            lasted: Duration::ZERO,
            began: None,
            ended: None,
        };
        let heard = hooks.hear(&exit(&merge, 2, 3)).unwrap();
        let end = HookEnd {
            lasted: heard.lasted,
            ..end
        };
        assert_eq!(heard, end);
        assert!(!hooks.is_running());
    }

    #[test]
    fn the_hooks_a_hook_starts_are_its_own_business() {
        let mut hooks = Hooks::default();
        let git = "a-P0001";
        let inner = "a-P0001/b-P0002";
        hooks.hear(&start(git, 0, "pre-commit"));
        assert_eq!(hooks.hear(&start(inner, 0, "post-checkout")), None);
        assert_eq!(hooks.hear(&exit(inner, 0, 1)), None);
        assert!(hooks.hear(&exit(git, 0, 0)).is_some());
    }

    #[test]
    fn the_hooks_of_a_server_are_not_the_ones_of_the_user() {
        let mut hooks = Hooks::default();
        assert_eq!(
            hooks.hear(&start("a-P0001/b-P0002", 0, "pre-receive")),
            None
        );
        assert!(!hooks.is_running());
    }

    #[test]
    fn the_script_says_why_it_failed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("pre-commit");
        for (script, code, said, expected) in [
            ("#!/bin/sh\n", 1, "no", HookTrouble::Refused),
            ("#!/bin/sh\r\n", -1, "", HookTrouble::WindowsLines),
            ("#!/usr/bin/env sh\r\n", 127, "", HookTrouble::WindowsLines),
            ("#!/bin/nosuch\n", -1, "", HookTrouble::BadFirstLine),
            (
                "#!/bin/sh\n",
                127,
                "a: not found",
                HookTrouble::MissingProgram,
            ),
            (
                "#!/bin/sh\n",
                2,
                "cannot open /dev/tty: No such device",
                HookTrouble::NeedsTerminal,
            ),
        ] {
            std::fs::write(&file, script).unwrap();
            assert_eq!(why(&file, code, said), expected, "{script:?} {code}");
        }
    }

    #[test]
    fn each_hook_has_its_own_words() {
        let at = |time| Moment::parse(time).unwrap();
        let mut written = Written::default();
        for (time, text) in [
            ("2026-12-25T23:59:58.000000Z", "one\n"),
            ("2026-12-26T00:00:01.000000Z", "\u{1b}[31mtwo\u{1b}[0m\n"),
            ("2026-12-26T00:00:03.000000Z", "three\n"),
        ] {
            written.pieces.push((at(time), text.into()));
        }
        let (from, to) = (
            at("2026-12-25T23:59:59.000000Z"),
            at("2026-12-26T00:00:01.500000Z"),
        );
        assert_eq!(written.between(Some(from), Some(to)), "two");
        assert_eq!(written.between(Some(from), None), "two\nthree");
        assert_eq!(written.between(None, None), "one\ntwo\nthree");
    }

    #[test]
    fn a_moment_of_git_is_one_of_fluxio() {
        let hours = Duration::from_micros((22 * 3600 + 17 * 60 + 33) * 1_000_000 + 33_881);
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(20_000 * 86_400) + hours;
        let expected = Moment::parse("2026-12-25T22:17:33.033881Z");
        assert_eq!(Some(Moment::of(time)), expected);
    }

    #[test]
    fn the_last_lines_are_the_ones_on_screen() {
        let said = "one\ntwo\n\nthree\n10 %\r20 %\n";
        assert_eq!(last_lines(said), ["two", "three", "20 %"]);
    }
}
